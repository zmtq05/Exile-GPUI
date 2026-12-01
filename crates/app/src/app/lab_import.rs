//! 미궁 배치 그림과 추적 자료의 저장·읽기, 클립보드 감시.

use std::{
    fs, io,
    path::{Path, PathBuf},
    pin::pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Context as _;
use exile_core::{
    lab::{Compass, is_compass_url, layout_crop, looks_like_compass_json},
    state::store::save_atomic_bytes,
};
use exile_platform::{clipboard, game};
use futures::future::select;
use gpui::{BackgroundExecutor, RenderImage};
use http_client::HttpClient;
use image::{ImageEncoder as _, RgbaImage, codecs::png::PngEncoder, imageops};

use super::MenuInput;
use crate::pobbin::fetch_raw_url;

pub(super) const POELAB: &str = "https://www.poelab.com/";
const WATCH_LIMIT: Duration = Duration::from_secs(10 * 60);
const WATCH_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct LabAssets {
    pub(super) image: Option<Arc<RenderImage>>,
    pub(super) compass: Option<Compass>,
}

/// 저장 파일. 쓰기와 읽기를 한 잠금으로 직렬화해 읽는 쪽이 반쯤 바뀐 쌍을 보지 않게 한다.
pub(super) struct LabFiles {
    image: PathBuf,
    compass: PathBuf,
    disk: Mutex<()>,
}

impl LabFiles {
    pub(super) fn new(home: &Path) -> Self {
        let dir = home.join("lab");
        Self {
            image: dir.join("layout.png"),
            compass: dir.join("compass.json"),
            disk: Mutex::new(()),
        }
    }

    /// 그림이 없으면 추적 자료도 쓰지 않는다.
    pub(super) fn load(&self) -> LabAssets {
        let _disk = self.disk.lock().unwrap();
        let image = match image::open(&self.image) {
            Ok(image) => Some(render_image(image.into_rgba8())),
            Err(image::ImageError::IoError(error)) if error.kind() == io::ErrorKind::NotFound => {
                None
            }
            Err(error) => {
                log::warn!("미궁 배치 그림을 읽지 못했습니다: {error}");
                None
            }
        };
        let compass = image
            .as_ref()
            .and_then(|_| match fs::read_to_string(&self.compass) {
                Ok(raw) => Compass::parse(&raw)
                    .inspect_err(|error| log::warn!("미궁 추적 자료를 읽지 못했습니다: {error}"))
                    .ok(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => {
                    log::warn!("미궁 추적 자료를 읽지 못했습니다: {error}");
                    None
                }
            });
        LabAssets { image, compass }
    }

    /// 새 그림은 이전 추적 자료와 짝이 아니므로 먼저 지운다.
    fn save_image(&self, png: &[u8]) -> anyhow::Result<()> {
        match fs::remove_file(&self.compass) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("이전 추적 자료를 지우지 못했습니다"),
        }
        save_atomic_bytes(&self.image, png)?;
        Ok(())
    }
}

pub(super) enum ImportUpdate {
    Image(Arc<RenderImage>),
    Compass(Compass),
    OpenBrowser(String),
    InvalidCompass,
    SaveFailed,
    Finished,
}

/// 게임이 전경을 잃은 동안 클립보드를 보고 가져온다. 결과는 쓰기를 마친 잠금 안에서 보내므로
/// 파일에 쓴 순서대로 조정자에 도착한다.
pub(super) struct ImportJob {
    pub(super) token: u64,
    pub(super) pid: u32,
    pub(super) files: Arc<LabFiles>,
    pub(super) client: Arc<dyn HttpClient>,
    pub(super) tx: async_channel::Sender<MenuInput>,
}

impl ImportJob {
    fn send(&self, update: ImportUpdate) {
        let _ = self.tx.try_send(MenuInput::LabImport {
            token: self.token,
            update,
        });
    }

    pub(super) async fn run(self, executor: BackgroundExecutor) {
        let watch = pin!(self.watch(&executor));
        let limit = pin!(executor.timer(WATCH_LIMIT));
        select(watch, limit).await;
        self.send(ImportUpdate::Finished);
    }

    async fn watch(&self, executor: &BackgroundExecutor) {
        let mut away = false;
        let mut sequence = 0;
        let mut has_image = false;
        loop {
            executor.timer(WATCH_INTERVAL).await;
            if game::foreground_pid() == Some(self.pid) {
                if away {
                    return;
                }
                continue;
            }
            let current = clipboard::sequence();
            if !std::mem::replace(&mut away, true) {
                // 게임이 전경을 잃은 때의 클립보드가 기준이다.
                sequence = current;
                continue;
            }
            if current == sequence {
                continue;
            }
            sequence = current;
            if !has_image {
                let Some(picture) = clipboard::read_image() else {
                    continue;
                };
                let (render, png) = match prepare_image(picture) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        log::warn!("복사한 그림을 처리하지 못했습니다: {error:#}");
                        continue;
                    }
                };
                let _disk = self.files.disk.lock().unwrap();
                match self.files.save_image(&png) {
                    Ok(()) => {
                        has_image = true;
                        self.send(ImportUpdate::Image(render));
                    }
                    Err(error) => {
                        log::warn!("미궁 배치 그림을 저장하지 못했습니다: {error:#}");
                        self.send(ImportUpdate::SaveFailed);
                        return;
                    }
                }
                continue;
            }
            let Some(text) = clipboard::read_text() else {
                continue;
            };
            let (raw, compass) = if is_compass_url(&text) {
                let url = text.trim().to_owned();
                let fetched = fetch_raw_url(Arc::clone(&self.client), &url, executor).await;
                match fetched
                    .ok()
                    .and_then(|raw| Compass::parse(&raw).ok().map(|compass| (raw, compass)))
                {
                    Some(found) => found,
                    None => {
                        self.send(ImportUpdate::OpenBrowser(url));
                        continue;
                    }
                }
            } else if looks_like_compass_json(&text) {
                match Compass::parse(&text) {
                    Ok(compass) => (text, compass),
                    Err(_) => {
                        self.send(ImportUpdate::InvalidCompass);
                        continue;
                    }
                }
            } else {
                continue;
            };
            let _disk = self.files.disk.lock().unwrap();
            match save_atomic_bytes(&self.files.compass, raw.as_bytes()) {
                Ok(()) => self.send(ImportUpdate::Compass(compass)),
                Err(error) => {
                    log::warn!("미궁 추적 자료를 저장하지 못했습니다: {error}");
                    self.send(ImportUpdate::SaveFailed);
                }
            }
            return;
        }
    }
}

/// 원본 크롭 영역이 들어가면 잘라서, 아니면 전체를 PNG로 인코딩한다.
fn prepare_image(
    picture: clipboard::ClipboardImage,
) -> anyhow::Result<(Arc<RenderImage>, Vec<u8>)> {
    let mut rgba = RgbaImage::from_raw(picture.width, picture.height, picture.rgba)
        .context("그림의 픽셀 수가 크기와 맞지 않습니다")?;
    if let Some((x, y, width, height)) = layout_crop(rgba.width(), rgba.height()) {
        rgba = imageops::crop_imm(&rgba, x, y, width, height).to_image();
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(
        &rgba,
        rgba.width(),
        rgba.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok((render_image(rgba), png))
}

/// GPUI의 `RenderImage`는 BGRA다.
fn render_image(mut rgba: RgbaImage) -> Arc<RenderImage> {
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(rgba)]))
}
