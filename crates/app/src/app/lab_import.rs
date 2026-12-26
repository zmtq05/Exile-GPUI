use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    pin::pin,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::Context as _;
use exile_core::lab::{Compass, is_compass_url, layout_crop, looks_like_compass_json};
use exile_platform::{clipboard, game};
use futures::future::select;
use gpui::{BackgroundExecutor, RenderImage};
use http_client::HttpClient;
use image::{ImageEncoder as _, RgbaImage, codecs::png::PngEncoder, imageops};
use tempfile::NamedTempFile;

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

pub(super) struct LabFiles {
    image: PathBuf,
    compass: PathBuf,
    disk: Mutex<()>,
    import_token: AtomicU64,
}

struct LabSnapshot {
    png: Vec<u8>,
    compass: io::Result<Vec<u8>>,
}

impl LabSnapshot {
    fn decode(self) -> LabAssets {
        let image = match image::load_from_memory_with_format(&self.png, image::ImageFormat::Png) {
            Ok(image) => render_image(image.into_rgba8()),
            Err(error) => {
                log::warn!("미궁 배치 그림을 읽지 못했습니다: {error}");
                return LabAssets::default();
            }
        };
        let compass = match self
            .compass
            .and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other))
        {
            Ok(raw) => Compass::parse(&raw)
                .inspect_err(|error| log::warn!("미궁 추적 자료를 읽지 못했습니다: {error}"))
                .ok(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                log::warn!("미궁 추적 자료를 읽지 못했습니다: {error}");
                None
            }
        };
        LabAssets {
            image: Some(image),
            compass,
        }
    }
}

impl LabFiles {
    pub(super) fn new(home: &Path) -> Self {
        let dir = home.join("lab");
        Self {
            image: dir.join("layout.png"),
            compass: dir.join("compass.json"),
            disk: Mutex::new(()),
            import_token: AtomicU64::new(0),
        }
    }

    pub(super) fn load(&self) -> LabAssets {
        match self.read_snapshot() {
            Ok(snapshot) => snapshot.decode(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => LabAssets::default(),
            Err(error) => {
                log::warn!("미궁 배치 그림을 읽지 못했습니다: {error}");
                LabAssets::default()
            }
        }
    }

    fn read_snapshot(&self) -> io::Result<LabSnapshot> {
        let _disk = self.disk.lock().unwrap();
        let png = fs::read(&self.image)?;
        let compass = fs::read(&self.compass);
        Ok(LabSnapshot { png, compass })
    }

    fn publish_image(&self, staged: NamedTempFile) -> anyhow::Result<()> {
        let backup = self.compass.with_extension("json.bak");
        let backed_up = match fs::symlink_metadata(&self.compass) {
            Ok(metadata) => {
                anyhow::ensure!(!metadata.is_dir(), "이전 추적 자료 경로가 폴더입니다");
                fs::rename(&self.compass, &backup)
                    .context("이전 추적 자료를 백업하지 못했습니다")?;
                true
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error).context("이전 추적 자료를 확인하지 못했습니다"),
        };
        let published = persist(staged, &self.image);
        if backed_up {
            if published.is_ok() {
                if let Err(error) = fs::remove_file(&backup) {
                    log::warn!("이전 추적 자료 백업을 지우지 못했습니다: {error}");
                }
            } else if let Err(error) = fs::rename(&backup, &self.compass) {
                log::warn!("이전 추적 자료를 복원하지 못했습니다: {error}");
            }
        }
        published?;
        Ok(())
    }

    pub(super) fn set_import_token(&self, token: u64) {
        self.import_token.store(token, Ordering::Release);
    }

    fn lock_for_import(&self, token: u64) -> Option<MutexGuard<'_, ()>> {
        let disk = self.disk.lock().unwrap();
        (self.import_token.load(Ordering::Acquire) == token).then_some(disk)
    }
}

fn stage(path: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let dir = path.parent().expect("미궁 자료 폴더");
    fs::create_dir_all(dir)?;
    let mut temp = NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn persist(staged: NamedTempFile, path: &Path) -> io::Result<()> {
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub(super) enum ImportUpdate {
    Image(Arc<RenderImage>),
    Compass(Compass),
    OpenBrowser(String),
    InvalidCompass,
    SaveFailed,
    ReturnedWithoutImage,
    Finished,
}

pub(super) struct ImportJob {
    pub(super) token: u64,
    pub(super) pid: u32,
    pub(super) launch_sequence: u32,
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
        let pid = self.pid;
        let watch = pin!(self.watch(
            &executor,
            Some(WATCH_INTERVAL),
            move || (game::foreground_pid() != Some(pid)).then(clipboard::sequence),
            clipboard::try_read_image,
        ));
        let limit = pin!(executor.timer(WATCH_LIMIT));
        select(watch, limit).await;
        self.send(ImportUpdate::Finished);
    }

    async fn watch(
        &self,
        executor: &BackgroundExecutor,
        wait_interval: Option<Duration>,
        mut next_outside_sequence: impl FnMut() -> Option<u32>,
        mut read_image: impl FnMut() -> Result<
            (u32, Option<clipboard::ClipboardImage>),
            clipboard::ClipboardError,
        >,
    ) {
        let mut away = false;
        let mut last_sequence = self.launch_sequence;
        let mut has_image = false;
        loop {
            if let Some(interval) = wait_interval {
                executor.timer(interval).await;
            }
            let Some(current) = next_outside_sequence() else {
                if away {
                    if !has_image {
                        self.send(ImportUpdate::ReturnedWithoutImage);
                    }
                    return;
                }
                continue;
            };
            away = true;
            if !has_image {
                let Some(picture) = inspect_clipboard(&mut last_sequence, current, &mut read_image)
                else {
                    continue;
                };
                let (render, png) = match prepare_image(picture) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        log::warn!("복사한 그림을 처리하지 못했습니다: {error:#}");
                        continue;
                    }
                };
                let saved = match stage(&self.files.image, &png) {
                    Ok(staged) => {
                        let Some(_disk) = self.files.lock_for_import(self.token) else {
                            return;
                        };
                        self.files.publish_image(staged)
                    }
                    Err(error) => Err(error.into()),
                };
                match saved {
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
            let Some(text) =
                inspect_clipboard(&mut last_sequence, current, clipboard::try_read_text)
            else {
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
            let saved = match stage(&self.files.compass, raw.as_bytes()) {
                Ok(staged) => {
                    let Some(_disk) = self.files.lock_for_import(self.token) else {
                        return;
                    };
                    persist(staged, &self.files.compass)
                }
                Err(error) => Err(error),
            };
            match saved {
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

fn inspect_clipboard<T>(
    last_sequence: &mut u32,
    current: u32,
    read: impl FnOnce() -> Result<(u32, Option<T>), clipboard::ClipboardError>,
) -> Option<T> {
    if current == *last_sequence {
        return None;
    }
    let result = read();
    if matches!(result, Err(clipboard::ClipboardError::TooLarge)) {
        *last_sequence = current;
    }
    let (sequence, content) = result.ok()?;
    *last_sequence = sequence;
    content
}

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

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use exile_core::state::store::save_atomic_bytes;
    use std::{sync::mpsc, thread};

    fn png(pixel: [u8; 4]) -> Vec<u8> {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&pixel, 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        png
    }

    fn compass_json(difficulty: &str) -> String {
        format!(
            r#"{{"difficulty":"{difficulty}","rooms":[{{"id":"start","name":"Start","x":0,"y":0}}]}}"#
        )
    }

    #[test]
    fn busy_text_clipboard_retries_the_same_sequence_until_inspected() {
        let mut last_sequence = 1;
        let busy = inspect_clipboard::<()>(&mut last_sequence, 2, || {
            Err(clipboard::ClipboardError::Open)
        });
        assert_eq!(busy, None);
        assert_eq!(last_sequence, 1);

        let ready = inspect_clipboard(&mut last_sequence, 2, || Ok((3, Some("copied"))));
        assert_eq!(ready, Some("copied"));
        assert_eq!(last_sequence, 3);
        assert_eq!(
            inspect_clipboard::<()>(&mut last_sequence, 3, || panic!()),
            None
        );

        assert_eq!(
            inspect_clipboard::<()>(&mut last_sequence, 4, || Ok((5, None))),
            None
        );
        assert_eq!(last_sequence, 5);
    }

    #[test]
    fn oversized_image_is_not_polled_again_until_the_clipboard_changes() {
        let mut last = 1;
        let image = inspect_clipboard::<clipboard::ClipboardImage>(&mut last, 2, || {
            Err(clipboard::ClipboardError::TooLarge)
        });
        assert_eq!(image, None);
        assert_eq!(last, 2);
        assert_eq!(
            inspect_clipboard::<()>(&mut last, 2, || unreachable!()),
            None
        );
    }

    #[test]
    fn busy_image_clipboard_retries_the_same_sequence() {
        let mut last_sequence = 1;
        let busy = inspect_clipboard::<clipboard::ClipboardImage>(&mut last_sequence, 2, || {
            Err(clipboard::ClipboardError::Open)
        });
        assert_eq!(busy, None);
        assert_eq!(last_sequence, 1);

        let picture = clipboard::ClipboardImage {
            width: 1,
            height: 1,
            rgba: vec![255, 0, 0, 255],
        };
        let ready = inspect_clipboard(&mut last_sequence, 2, || Ok((2, Some(picture))));
        assert_eq!(ready.unwrap().rgba, [255, 0, 0, 255]);
        assert_eq!(last_sequence, 2);
    }

    pub(in crate::app) fn watch_first_outside_observation(
        sequence: u32,
        read_image: impl FnMut() -> Result<
            (u32, Option<clipboard::ClipboardImage>),
            clipboard::ClipboardError,
        >,
    ) -> Vec<MenuInput> {
        let dir = tempfile::tempdir().unwrap();
        let executor = BackgroundExecutor::new(Arc::new(gpui::TestDispatcher::new(21)));
        let (tx, rx) = async_channel::unbounded();
        let files = Arc::new(LabFiles::new(dir.path()));
        files.set_import_token(1);
        let job = ImportJob {
            token: 1,
            pid: 1,
            launch_sequence: 10,
            files,
            client: http_client::FakeHttpClient::with_404_response(),
            tx,
        };
        let mut observations = [Some(sequence), None].into_iter();
        futures::executor::block_on(job.watch(
            &executor,
            None,
            || observations.next().unwrap(),
            read_image,
        ));
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn first_outside_observation_imports_image_copied_after_launch() {
        let updates = watch_first_outside_observation(11, || {
            Ok((
                11,
                Some(clipboard::ClipboardImage {
                    width: 1,
                    height: 1,
                    rgba: vec![255, 0, 0, 255],
                }),
            ))
        });
        assert!(matches!(
            updates.as_slice(),
            [MenuInput::LabImport {
                token: 1,
                update: ImportUpdate::Image(_),
            }]
        ));
    }

    #[test]
    fn returning_with_an_unchanged_clipboard_reports_the_missing_image() {
        let updates = watch_first_outside_observation(10, || {
            panic!("unchanged clipboard should not be read")
        });
        assert!(matches!(
            updates.as_slice(),
            [MenuInput::LabImport {
                token: 1,
                update: ImportUpdate::ReturnedWithoutImage,
            }]
        ));
    }

    #[test]
    fn load_returns_valid_image_and_compass() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();

        let assets = files.load();
        let image = assets.image.unwrap();
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
        assert_eq!(assets.compass.unwrap().difficulty, "Normal");
    }

    #[test]
    fn load_discards_compass_when_image_is_missing_or_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();

        let missing = files.load();
        assert!(missing.image.is_none() && missing.compass.is_none());

        save_atomic_bytes(&files.image, b"corrupt PNG").unwrap();
        let corrupt = files.load();
        assert!(corrupt.image.is_none() && corrupt.compass.is_none());
    }

    #[test]
    fn load_keeps_image_when_compass_is_missing_or_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();

        let missing = files.load();
        assert!(missing.image.is_some() && missing.compass.is_none());

        save_atomic_bytes(&files.compass, b"\xff").unwrap();
        let invalid_utf8 = files.load();
        assert!(invalid_utf8.image.is_some() && invalid_utf8.compass.is_none());

        save_atomic_bytes(&files.compass, b"{").unwrap();
        let malformed = files.load();
        assert!(malformed.image.is_some() && malformed.compass.is_none());
    }

    #[test]
    fn decoding_snapshot_uses_both_files_from_before_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();
        let snapshot = files.read_snapshot().unwrap();

        save_atomic_bytes(&files.image, &png([0, 0, 255, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Cruel").as_bytes()).unwrap();

        let assets = snapshot.decode();
        let image = assets.image.unwrap();
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
        assert_eq!(assets.compass.unwrap().difficulty, "Normal");
    }

    #[test]
    fn invalidation_before_publication_rejects_staged_import() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        files.set_import_token(1);
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();
        let staged = stage(&files.image, &png([0, 0, 255, 255])).unwrap();
        files.set_import_token(0);
        assert!(files.lock_for_import(1).is_none());
        drop(staged);

        let assets = files.load();
        assert_eq!(
            assets.image.unwrap().as_bytes(0).unwrap(),
            &[0, 0, 255, 255]
        );
        assert_eq!(assets.compass.unwrap().difficulty, "Normal");
    }

    #[test]
    fn invalidation_does_not_wait_for_publication_and_reload_gets_the_committed_layout() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        files.set_import_token(1);
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();
        let staged = stage(&files.image, &png([0, 0, 255, 255])).unwrap();
        let disk = files.lock_for_import(1).unwrap();

        let assets = thread::scope(|scope| {
            let (invalidated, done) = mpsc::channel();
            let files = &files;
            let reload = scope.spawn(move || {
                files.set_import_token(0);
                invalidated.send(()).unwrap();
                files.load()
            });
            let invalidated_before_publish = done.recv_timeout(Duration::from_secs(10));
            files.publish_image(staged).unwrap();
            assert!(!files.compass.with_extension("json.bak").exists());
            drop(disk);
            invalidated_before_publish.unwrap();
            reload.join().unwrap()
        });
        assert!(files.lock_for_import(1).is_none());
        assert_eq!(
            assets.image.unwrap().as_bytes(0).unwrap(),
            &[255, 0, 0, 255]
        );
        assert!(assets.compass.is_none());
    }

    #[test]
    fn failed_compass_backup_keeps_existing_image() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        let original = png([255, 0, 0, 255]);
        save_atomic_bytes(&files.image, &original).unwrap();
        fs::create_dir(&files.compass).unwrap();
        let staged = stage(&files.image, &png([0, 0, 255, 255])).unwrap();

        let _disk = files.lock_for_import(0).unwrap();
        assert!(files.publish_image(staged).is_err());
        assert_eq!(fs::read(&files.image).unwrap(), original);
        assert!(files.compass.is_dir());
    }

    #[test]
    #[cfg(windows)]
    fn failed_png_replacement_keeps_existing_image_and_compass() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        let original_png = png([255, 0, 0, 255]);
        let original_compass = compass_json("Normal");
        save_atomic_bytes(&files.image, &original_png).unwrap();
        save_atomic_bytes(&files.compass, original_compass.as_bytes()).unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&files.image)
            .unwrap();
        let staged = stage(&files.image, &png([0, 0, 255, 255])).unwrap();
        let _disk = files.lock_for_import(0).unwrap();
        assert!(files.publish_image(staged).is_err());
        drop(locked);
        assert_eq!(fs::read(&files.image).unwrap(), original_png);
        assert_eq!(
            fs::read(&files.compass).unwrap(),
            original_compass.as_bytes()
        );
        assert!(!files.compass.with_extension("json.bak").exists());
    }
}
