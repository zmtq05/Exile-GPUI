use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Component, Path};
use std::thread;

use anyhow::{Context, ensure};
use dds::{ColorFormat, Decoder, Format, ImageViewMut, Offset, Size, header::Header};
use image::{GenericImageView, Rgba, RgbaImage, imageops};
use serde::Deserialize;

use exile_core::{
    chat_macros::{fast_travel_icon_destinations, fast_travel_icon_kind},
    datapack::icon_path,
    game::Game,
    guide::Icon as GuideIcon,
    item_icons,
    rune_ninja::rune_icon_kind,
    stash_ninja::Unit,
};

use crate::config::BuildConfig;
use crate::staging;

pub(crate) const INCOMPLETE_FILE: &str = ".assets-incomplete";
pub(crate) const SOURCE_PATCH_FILE: &str = "build-cache/assets_patch.txt";

#[derive(Deserialize)]
struct Manifest {
    patch: String,
    icons: Vec<Icon>,
}

#[derive(Deserialize)]
struct Icon {
    kind: String,
    sheet: String,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    points: Option<u16>,
}

fn icon_kinds(game: Game) -> impl Iterator<Item = String> {
    GuideIcon::SPRITES
        .into_iter()
        .map(|(_, kind)| kind.to_owned())
        .chain(fast_travel_icon_destinations(game).map(fast_travel_icon_kind))
}

/// 없어도 팩을 만드는 그림(창고 시세 화폐, 스마트키 안내의 아이템). `-AssetsFrom`으로 이 그림을
/// 뽑기 전의 에셋을 다시 쓸 수 있고, 앱은 그림이 없으면 이름만 적는다.
fn optional_icon_kinds(game: Game) -> impl Iterator<Item = &'static str> {
    Unit::ALL
        .into_iter()
        .filter_map(Unit::icon_kind)
        .chain(item_icons::kinds(game).iter().copied())
}

pub(crate) fn staged_files(game: Game) -> impl Iterator<Item = String> {
    icon_kinds(game)
        .map(|kind| icon_path(&kind))
        .chain(GuideIcon::DIRECTIONS.map(|icon| icon.pack_path().to_owned()))
}

pub(crate) fn optional_staged_files(game: Game) -> impl Iterator<Item = String> {
    optional_icon_kinds(game).map(icon_path)
}

/// 룬형성 시세가 알아볼 룬 그림. 룬은 패치로 늘 수 있어 추출 도구의 `icons.ts`에 있는 만큼 싣는다.
fn is_rune_kind(kind: &str) -> bool {
    kind.starts_with(&rune_icon_kind(""))
}

pub(crate) fn staged_rune_files(staging: &Path) -> anyhow::Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(staging.join("icons"))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.strip_suffix(".png").is_some_and(is_rune_kind) {
            files.push(format!("icons/{name}"));
        }
    }
    files.sort_unstable();
    Ok(files)
}

pub fn run(build_dir: &Path, cfg: &BuildConfig, source_patch: &str) -> anyhow::Result<()> {
    let staging = cfg.staging_dir(build_dir);
    staging::publish_files(&staging, INCOMPLETE_FILE, || {
        build_assets(build_dir, cfg, source_patch, &staging)
    })
}

fn build_assets(
    build_dir: &Path,
    cfg: &BuildConfig,
    source_patch: &str,
    staging: &Path,
) -> anyhow::Result<()> {
    let source_patch_file = staging.join(SOURCE_PATCH_FILE);
    for relative in staged_files(cfg.game).chain(optional_staged_files(cfg.game)) {
        staging::metadata_if_present(&staging.join(relative))?;
    }
    staging::metadata_if_present(&source_patch_file)?;

    let raw = build_dir.join("raw").join(source_patch);
    let icons_dir = raw.join("icons");
    let manifest_path = icons_dir.join("manifest.json");
    let mut manifest: Manifest = serde_json::from_reader(BufReader::new(
        File::open(&manifest_path)
            .with_context(|| format!("{} 열기 실패", manifest_path.display()))?,
    ))
    .with_context(|| format!("{} JSON 오류", manifest_path.display()))?;
    ensure!(
        manifest.patch == source_patch,
        "아이콘 manifest 패치 {} != 원본 패치 {source_patch}",
        manifest.patch
    );
    validate_icons(&manifest.icons, cfg.game)?;
    fs::create_dir_all(staging.join("icons"))?;
    for kind in optional_icon_kinds(cfg.game) {
        if !manifest.icons.iter().any(|icon| icon.kind == kind) {
            let stale = staging.join(icon_path(kind));
            if staging::metadata_if_present(&stale)?.is_some() {
                fs::remove_file(&stale)
                    .with_context(|| format!("{} 제거 실패", stale.display()))?;
            }
        }
    }
    for stale in staged_rune_files(staging)? {
        let stale = staging.join(stale);
        fs::remove_file(&stale).with_context(|| format!("{} 제거 실패", stale.display()))?;
    }
    manifest
        .icons
        .sort_unstable_by(|a, b| a.sheet.cmp(&b.sheet));
    let groups: Vec<_> = manifest.icons.chunk_by(|a, b| a.sheet == b.sheet).collect();
    let workers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4);
    let chunk_size = groups.len().div_ceil(workers).max(1);
    thread::scope(|scope| {
        let mut jobs = Vec::new();
        for chunk in groups.chunks(chunk_size) {
            let icons_dir = &icons_dir;
            jobs.push(scope.spawn(move || {
                for icons in chunk {
                    build_sheet(icons_dir, staging, icons)?;
                }
                Ok::<(), anyhow::Error>(())
            }));
        }
        for job in jobs {
            job.join().unwrap()?;
        }
        Ok::<(), anyhow::Error>(())
    })?;
    fs::create_dir_all(source_patch_file.parent().unwrap())?;
    fs::write(&source_patch_file, source_patch)
        .with_context(|| format!("{} 쓰기 실패", source_patch_file.display()))
}

fn build_sheet(icons_dir: &Path, staging: &Path, icons: &[Icon]) -> anyhow::Result<()> {
    let path = icons_dir.join(&icons[0].sheet);
    let decode_error = || format!("{} DDS 해제 실패", path.display());
    let mut decoder = open_sheet(&path).with_context(decode_error)?;
    let size = decoder.main_size();
    // BC7 부분 읽기도 가로 한 줄의 블록은 모두 읽는다. 겹쳐 읽는 줄까지 세어
    // 시트 전체보다 적을 때만 아이콘별로 푼다.
    let block_rows: u64 = icons
        .iter()
        .map(|icon| (u64::from(icon.y % 4) + u64::from(icon.height)).div_ceil(4))
        .sum();
    let sparse =
        decoder.format() == Format::BC7_UNORM && block_rows < u64::from(size.height.div_ceil(4));
    let sheet = if sparse {
        None
    } else {
        Some(decode(&mut decoder, None).with_context(decode_error)?)
    };
    for (index, icon) in icons.iter().enumerate() {
        let crop_error = || format!("{}: {} 아이콘 자르기 실패", path.display(), icon.kind);
        check_rect(size, icon).with_context(crop_error)?;
        let sprite = if let Some(sheet) = &sheet {
            trim(
                sheet.view(icon.x, icon.y, icon.width, icon.height),
                &icon.kind,
            )
        } else {
            if index != 0 {
                decoder
                    .rewind_to_previous_surface()
                    .with_context(decode_error)?;
            }
            let region = decode(&mut decoder, Some(icon)).with_context(decode_error)?;
            trim(region.view(0, 0, icon.width, icon.height), &icon.kind)
        }
        .with_context(crop_error)?;
        if let Some(points) = icon.points {
            for (step, direction) in (0..).zip(GuideIcon::DIRECTIONS) {
                save_direction(
                    &sprite,
                    step * 45 - i32::from(points),
                    &staging.join(direction.pack_path()),
                )?;
            }
        } else {
            save_png(&sprite, &staging.join(icon_path(&icon.kind)))?;
        }
    }
    Ok(())
}

fn validate_icons(icons: &[Icon], game: Game) -> anyhow::Result<()> {
    let required: Vec<String> = icon_kinds(game).collect();
    let mut kinds = BTreeSet::new();
    for icon in icons {
        let kind = icon.kind.as_str();
        ensure!(
            kind == "direction"
                || required.iter().any(|known| known == kind)
                || optional_icon_kinds(game).any(|known| known == kind)
                || (game == Game::Poe2 && is_rune_kind(kind)),
            "알 수 없는 아이콘: {kind}"
        );
        ensure!(kinds.insert(kind), "중복 아이콘: {kind}");
        ensure!(
            match icon.points {
                Some(points) => kind == "direction" && points < 360,
                None => kind != "direction",
            },
            "{kind}: 잘못된 원본 방향"
        );
        ensure!(
            !icon.sheet.is_empty()
                && Path::new(&icon.sheet)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_))),
            "{kind}: 잘못된 DDS 상대 경로: {}",
            icon.sheet
        );
    }
    for kind in required.iter().map(String::as_str).chain(["direction"]) {
        ensure!(kinds.contains(kind), "필수 아이콘 누락: {kind}");
    }
    Ok(())
}

fn open_sheet(path: &Path) -> anyhow::Result<Decoder<BufReader<File>>> {
    let file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let decoder = Decoder::new(BufReader::new(file))?;
    ensure!(decoder.layout().is_texture(), "단일 DDS 텍스처가 아닙니다");
    // UI 시트는 BC7, 아이템 그림(`Art/2DItems/`)은 압축하지 않은 RGBA다.
    ensure!(
        matches!(decoder.format(), Format::BC7_UNORM | Format::R8G8B8A8_UNORM),
        "지원하지 않는 DDS 형식: {:?}",
        decoder.format()
    );
    let header_len: u64 = match decoder.header() {
        Header::Dx9(_) => 128,
        Header::Dx10(_) => 148,
    };
    let first_mip = decoder.surface_info().context("DDS 첫 밉이 없습니다")?;
    ensure!(
        first_mip.data_len() <= file_len.saturating_sub(header_len),
        "DDS 첫 밉 데이터가 잘렸습니다"
    );
    Ok(decoder)
}

fn decode(
    decoder: &mut Decoder<BufReader<File>>,
    icon: Option<&Icon>,
) -> anyhow::Result<RgbaImage> {
    let size = icon.map_or_else(|| decoder.main_size(), |i| Size::new(i.width, i.height));
    let mut pixels = RgbaImage::new(size.width, size.height);
    let view =
        ImageViewMut::new(&mut pixels, size, ColorFormat::RGBA_U8).context("잘못된 DDS 크기")?;
    match icon {
        Some(i) => decoder.read_surface_rect(view, Offset::new(i.x, i.y))?,
        None => decoder.read_surface(view)?,
    }
    Ok(pixels)
}

fn check_rect(size: Size, icon: &Icon) -> anyhow::Result<()> {
    ensure!(
        icon.width > 0
            && icon.height > 0
            && icon
                .x
                .checked_add(icon.width)
                .is_some_and(|x| x <= size.width)
            && icon
                .y
                .checked_add(icon.height)
                .is_some_and(|y| y <= size.height),
        "DDS 사각형이 시트 범위를 벗어났습니다"
    );
    Ok(())
}

fn trim(view: image::SubImage<&RgbaImage>, kind: &str) -> anyhow::Result<RgbaImage> {
    let (x, y, w, h) = alpha_bounds(&*view).context("보이는 픽셀이 없습니다")?;
    // 앱은 룬이 칸 안 어디에 있는지까지 견주므로 룬 그림의 여백은 자르지 않는다.
    if is_rune_kind(kind) {
        return Ok(view.to_image());
    }
    Ok(view.view(x, y, w, h).to_image())
}

fn alpha_bounds(image: &impl GenericImageView<Pixel = Rgba<u8>>) -> Option<(u32, u32, u32, u32)> {
    let (mut left, mut top) = image.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for (x, y, pixel) in image.pixels() {
        if pixel[3] != 0 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
    }
    (left != image.width()).then(|| (left, top, right - left + 1, bottom - top + 1))
}

fn save_png(pixels: &RgbaImage, path: &Path) -> anyhow::Result<()> {
    pixels
        .save(path)
        .with_context(|| format!("{} PNG 쓰기 실패", path.display()))
}

fn save_direction(source: &RgbaImage, clockwise: i32, path: &Path) -> anyhow::Result<()> {
    let angle = clockwise.rem_euclid(360);
    let rotated = match angle {
        0 => return save_png(source, path),
        90 => imageops::rotate90(source),
        180 => imageops::rotate180(source),
        270 => imageops::rotate270(source),
        _ => {
            let rotated = rotate(source, angle);
            let (x, y, w, h) = alpha_bounds(&rotated).context("회전 후 보이는 픽셀이 없습니다")?;
            if (w, h) == rotated.dimensions() {
                rotated
            } else {
                imageops::crop_imm(&rotated, x, y, w, h).to_image()
            }
        }
    };
    save_png(&rotated, path)
}

fn rotate(source: &RgbaImage, clockwise: i32) -> RgbaImage {
    let (sin, cos) = f64::from(clockwise).to_radians().sin_cos();
    let (w, h) = (f64::from(source.width()), f64::from(source.height()));
    let width = ((w + 1.0) * cos.abs() + (h + 1.0) * sin.abs()).ceil() as u32;
    let height = ((w + 1.0) * sin.abs() + (h + 1.0) * cos.abs()).ceil() as u32;
    let out_x = f64::from(width - 1) * 0.5;
    let out_y = f64::from(height - 1) * 0.5;
    let src_x = (w - 1.0) * 0.5;
    let src_y = (h - 1.0) * 0.5;
    RgbaImage::from_fn(width, height, |x, y| {
        let dx = f64::from(x) - out_x;
        let dy = f64::from(y) - out_y;
        sample(
            source,
            cos * dx + sin * dy + src_x,
            -sin * dx + cos * dy + src_y,
        )
    })
}

fn sample(source: &RgbaImage, x: f64, y: f64) -> Rgba<u8> {
    let (x0, y0) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x0 as f64, y - y0 as f64);
    let mut alpha = 0.0;
    let mut rgb = [0.0; 3];
    for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
        for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
            if let (Ok(x), Ok(y)) = (u32::try_from(x0 + dx), u32::try_from(y0 + dy))
                && let Some(pixel) = source.get_pixel_checked(x, y)
            {
                let weight = wx * wy * f64::from(pixel[3]);
                alpha += weight;
                for (sum, component) in rgb.iter_mut().zip(pixel.0) {
                    *sum += weight * f64::from(component);
                }
            }
        }
    }
    let a = alpha.round() as u8;
    if a == 0 {
        Rgba([0; 4])
    } else {
        let [r, g, b] = rgb.map(|value| (value / alpha).round() as u8);
        Rgba([r, g, b, a])
    }
}

#[cfg(test)]
mod tests {
    use exile_core::chat_macros::fast_travel_icon_path;

    use super::*;

    #[test]
    fn guide_icons_are_staged_once_including_the_shared_town_icon() {
        let staged: Vec<_> = staged_files(Game::Poe1).collect();
        for (icon, kind) in GuideIcon::SPRITES {
            assert_eq!(icon.pack_path(), icon_path(kind));
        }
        for icon in GuideIcon::assets().chain([GuideIcon::Logout]) {
            assert_eq!(
                staged
                    .iter()
                    .filter(|path| path.as_str() == icon.pack_path())
                    .count(),
                1,
                "{icon:?}"
            );
        }
    }

    #[test]
    fn currency_icons_are_staged_where_the_app_loads_them() {
        let staged: Vec<_> = optional_staged_files(Game::Poe1).collect();
        for unit in [Unit::Chaos, Unit::Exalted, Unit::Divine] {
            let path = unit.icon_path().expect("화폐 단위");
            assert!(staged.contains(&path), "{path}");
        }
        assert_eq!(Unit::Trend.icon_path(), None);
    }

    #[test]
    fn item_pictures_are_staged_only_for_their_game() {
        for (game, own, other) in [
            (Game::Poe1, item_icons::OIL, item_icons::EMOTION),
            (Game::Poe2, item_icons::EMOTION, item_icons::OIL),
        ] {
            let staged: Vec<_> = optional_staged_files(game).collect();
            assert!(staged.contains(&item_icons::path(own)), "{own}");
            assert!(!staged.contains(&item_icons::path(other)), "{other}");
        }
    }

    #[test]
    fn fast_travel_icons_are_staged_where_the_app_loads_them() {
        for game in [Game::Poe1, Game::Poe2] {
            let staged: Vec<_> = staged_files(game).collect();
            for destination in fast_travel_icon_destinations(game) {
                assert!(
                    staged.contains(&fast_travel_icon_path(destination)),
                    "{destination}"
                );
            }
        }
    }
}
