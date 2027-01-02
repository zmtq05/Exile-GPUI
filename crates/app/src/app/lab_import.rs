use std::{
    fs, io,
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
use futures::future::{Either, select};
use gpui::{BackgroundExecutor, RenderImage};
use image::{ImageEncoder as _, RgbaImage, codecs::png::PngEncoder, imageops};
use tempfile::NamedTempFile;

use super::MenuInput;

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
    pending_image: PathBuf,
    previous_compass: PathBuf,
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
            pending_image: dir.join("layout.png.pending"),
            previous_compass: dir.join("compass.json.previous"),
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
        let _disk = self
            .disk
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let recovery = self
            .recover()
            .map_err(|error| io::Error::other(format!("백업 복구 실패: {error}")));
        let png = fs::read(&self.image)?;
        let compass = recovery.and_then(|()| fs::read(&self.compass));
        Ok(LabSnapshot { png, compass })
    }

    fn recover(&self) -> io::Result<()> {
        self.recover_staged_publish()?;
        self.recover_legacy_compass_backup()
    }

    fn recover_staged_publish(&self) -> io::Result<()> {
        if !regular_file_exists(&self.pending_image)? {
            return Ok(());
        }
        copy_or_clear(&self.previous_compass, &self.compass)?;
        fs::remove_file(&self.pending_image)?;
        self.clear_previous_compass();
        Ok(())
    }

    fn recover_legacy_compass_backup(&self) -> io::Result<()> {
        let backup = self.compass.with_extension("json.bak");
        if self.compass.try_exists()? || !regular_file_exists(&backup)? {
            return Ok(());
        }
        if regular_file_exists(&self.image)?
            && fs::metadata(&self.image)?.modified()? > fs::metadata(&backup)?.modified()?
        {
            fs::remove_file(backup)
        } else {
            fs::rename(backup, &self.compass)
        }
    }

    fn publish(&self, image: NamedTempFile, compass: Option<NamedTempFile>) -> anyhow::Result<()> {
        self.recover()?;
        remove_if_present(&self.compass.with_extension("json.bak"))?;
        copy_or_clear(&self.compass, &self.previous_compass)?;
        persist(image, &self.pending_image)?;
        let published = match compass {
            Some(staged) => persist(staged, &self.compass),
            None => remove_if_present(&self.compass),
        }
        .and_then(|()| fs::rename(&self.pending_image, &self.image));
        if let Err(error) = published {
            self.recover()
                .context("이전 추적 자료를 복원하지 못했습니다")?;
            return Err(error.into());
        }
        self.clear_previous_compass();
        Ok(())
    }

    fn clear_previous_compass(&self) {
        if let Err(error) = remove_if_present(&self.previous_compass) {
            log::warn!("이전 추적 자료 백업을 지우지 못했습니다: {error}");
        }
    }

    pub(super) fn set_import_token(&self, token: u64) {
        self.import_token.store(token, Ordering::Release);
    }

    fn lock_for_import(&self, token: u64) -> Option<MutexGuard<'_, ()>> {
        let disk = self
            .disk
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (self.import_token.load(Ordering::Acquire) == token).then_some(disk)
    }
}

fn regular_file_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !exile_core::paths::is_link_or_reparse(&meta) => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "미궁 자료가 일반 파일이 아닙니다",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn copy_or_clear(source: &Path, target: &Path) -> io::Result<()> {
    if regular_file_exists(source)? {
        persist(stage(target, &fs::read(source)?)?, target)
    } else {
        remove_if_present(target)
    }
}

fn stage(path: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("미궁 자료 폴더가 없습니다"))?;
    fs::create_dir_all(dir)?;
    exile_core::state::store::stage_bytes_in(dir, bytes)
}

fn persist(staged: NamedTempFile, path: &Path) -> io::Result<()> {
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[derive(Clone)]
pub(super) enum CompassFailure {
    LinkOnly(String),
    Invalid,
}

pub(super) enum ImportUpdate {
    ImageCopied,
    Pending(
        Arc<RenderImage>,
        futures::channel::oneshot::Sender<()>,
        Option<CompassFailure>,
    ),
    Saved(LabAssets),
    CompassFailed(CompassFailure),
    SaveFailed,
    ReturnedWithoutImage,
    Finished,
}

pub(super) struct ImportJob {
    pub(super) token: u64,
    pub(super) pid: u32,
    pub(super) launch_sequence: u32,
    pub(super) files: Arc<LabFiles>,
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
        self.watch(
            &executor,
            Some(WATCH_INTERVAL),
            move || (game::foreground_pid() == Some(pid), clipboard::sequence()),
            clipboard::try_read_image,
            clipboard::try_read_text,
        )
        .await;
        self.send(ImportUpdate::Finished);
    }

    async fn watch(
        &self,
        executor: &BackgroundExecutor,
        wait_interval: Option<Duration>,
        mut observe: impl FnMut() -> (bool, u32),
        mut read_image: impl FnMut() -> Result<
            (u32, Option<clipboard::ClipboardImage>),
            clipboard::ClipboardError,
        >,
        mut read_text: impl FnMut() -> Result<(u32, Option<String>), clipboard::ClipboardError>,
    ) {
        let mut limit = pin!(executor.timer(WATCH_LIMIT));
        let mut retries = 4;
        let mut failure = None;
        let mut away = false;
        let mut last_sequence = self.launch_sequence;
        let mut image = None;
        let mut pair = None;
        loop {
            if let Some(interval) = wait_interval
                && let Either::Left(_) =
                    select(limit.as_mut(), pin!(executor.timer(interval))).await
            {
                if image.is_none() {
                    return;
                }
                break;
            }
            let (in_game, current) = observe();
            if in_game && !away {
                continue;
            }
            away = true;
            let before_read = last_sequence;
            if image.is_none() {
                if let Some(picture) =
                    inspect_clipboard(&mut last_sequence, current, &mut read_image)
                {
                    match prepare_image(picture) {
                        Ok(prepared) => {
                            image = Some(prepared);
                            if !in_game {
                                self.send(ImportUpdate::ImageCopied);
                            }
                        }
                        Err(error) => log::warn!("복사한 그림을 처리하지 못했습니다: {error:#}"),
                    }
                }
            } else if let Some(text) =
                inspect_clipboard(&mut last_sequence, current, &mut read_text)
            {
                match read_compass(text) {
                    Ok(result) => pair = result,
                    Err(reason) => {
                        if !in_game {
                            self.send(ImportUpdate::CompassFailed(reason.clone()));
                        }
                        failure = Some(reason);
                    }
                }
            }
            if in_game && current != before_read && last_sequence == before_read && retries > 0 {
                retries -= 1;
                continue;
            }
            if in_game || pair.is_some() {
                break;
            }
        }
        let Some((render, png)) = image else {
            self.send(ImportUpdate::ReturnedWithoutImage);
            return;
        };
        if pair.is_none() {
            let (confirm, decision) = futures::channel::oneshot::channel();
            self.send(ImportUpdate::Pending(Arc::clone(&render), confirm, failure));
            if decision.await.is_err() {
                return;
            }
        }
        if let Err(error) = self.save(render, &png, pair) {
            log::warn!("미궁 자료를 저장하지 못했습니다: {error:#}");
            self.send(ImportUpdate::SaveFailed);
        }
    }

    fn save(
        &self,
        render: Arc<RenderImage>,
        png: &[u8],
        pair: Option<(String, Compass)>,
    ) -> anyhow::Result<()> {
        let image = stage(&self.files.image, png)?;
        let compass = pair
            .as_ref()
            .map(|(raw, _)| stage(&self.files.compass, raw.as_bytes()))
            .transpose()?;
        let Some(_disk) = self.files.lock_for_import(self.token) else {
            return Ok(());
        };
        self.files.publish(image, compass)?;
        self.send(ImportUpdate::Saved(LabAssets {
            image: Some(render),
            compass: pair.map(|(_, compass)| compass),
        }));
        Ok(())
    }
}

/// Poelab은 봇 확인으로 앱의 요청을 막는다. 링크는 받지 않고 브라우저로 열게 넘긴다.
fn read_compass(text: String) -> Result<Option<(String, Compass)>, CompassFailure> {
    if is_compass_url(&text) {
        Err(CompassFailure::LinkOnly(text.trim().to_owned()))
    } else if looks_like_compass_json(&text) {
        Compass::parse(&text)
            .map(|compass| Some((text, compass)))
            .map_err(|_| CompassFailure::Invalid)
    } else {
        Ok(None)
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
    let (sequence, content) = match read() {
        Ok(value) => value,
        Err(clipboard::ClipboardError::TooLarge) => (current, None),
        Err(_) => return None,
    };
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
    fn read_error_retries_the_same_sequence_on_next_poll() {
        let mut last_sequence = 10;
        assert_eq!(
            inspect_clipboard::<clipboard::ClipboardImage>(&mut last_sequence, 11, || {
                Err(clipboard::ClipboardError::Read)
            }),
            None
        );
        assert!(inspect_clipboard(&mut last_sequence, 11, copied_image).is_some());
        assert_eq!(last_sequence, 11);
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

    fn test_job(files: Arc<LabFiles>) -> (ImportJob, async_channel::Receiver<MenuInput>) {
        let (tx, rx) = async_channel::unbounded();
        files.set_import_token(1);
        (
            ImportJob {
                token: 1,
                pid: 1,
                launch_sequence: 10,
                files,
                tx,
            },
            rx,
        )
    }

    fn copied_image() -> Result<(u32, Option<clipboard::ClipboardImage>), clipboard::ClipboardError>
    {
        Ok((
            11,
            Some(clipboard::ClipboardImage {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 255, 255],
            }),
        ))
    }

    #[test]
    fn polling_timeout_keeps_captured_image_for_confirmation() {
        confirm_after_limit(false);
    }

    #[test]
    fn pending_confirmation_survives_watch_limit() {
        confirm_after_limit(true);
    }

    fn assert_image_copied(rx: &async_channel::Receiver<MenuInput>) {
        assert!(matches!(
            rx.try_recv(),
            Ok(MenuInput::LabImport {
                token: 1,
                update: ImportUpdate::ImageCopied
            })
        ));
    }

    fn confirm_after_limit(return_to_game: bool) {
        use futures::FutureExt as _;
        let dir = tempfile::tempdir().unwrap();
        let files = Arc::new(LabFiles::new(dir.path()));
        let (job, rx) = test_job(files.clone());
        let app = gpui::TestAppContext::single();
        let mut observations = [(false, 11), (return_to_game, 11)].into_iter();
        let mut watch = pin!(job.watch(
            app.background_executor(),
            Some(WATCH_INTERVAL),
            || observations.next().unwrap(),
            copied_image,
            || unreachable!(),
        ));
        assert!(watch.as_mut().now_or_never().is_none());
        for _ in 0..2 {
            app.advance_clock(WATCH_INTERVAL);
            assert!(watch.as_mut().now_or_never().is_none());
        }
        assert_image_copied(&rx);
        assert_eq!(rx.len(), usize::from(return_to_game));
        app.advance_clock(WATCH_LIMIT);
        assert!(
            watch.as_mut().now_or_never().is_none(),
            "watch discarded image at limit"
        );
        let MenuInput::LabImport {
            update: ImportUpdate::Pending(_, confirm, None),
            ..
        } = rx.try_recv().unwrap()
        else {
            panic!("missing preview after limit")
        };
        assert!(!files.image.exists());
        confirm.send(()).unwrap();
        assert!(watch.as_mut().now_or_never().is_some());
        assert_eq!(fs::read(&files.image).unwrap(), png([0, 0, 255, 255]));
    }

    #[test]
    fn busy_clipboard_on_return_retries_before_reporting_missing_image() {
        assert_return_retry(clipboard::ClipboardError::Open);
    }

    #[test]
    fn read_error_on_return_retries_before_reporting_missing_image() {
        assert_return_retry(clipboard::ClipboardError::Read);
    }

    fn assert_return_retry(error: clipboard::ClipboardError) {
        let mut attempts = 0;
        let updates = watch_first_outside_observation(10, 11, || {
            attempts += 1;
            if attempts == 1 {
                Err(error)
            } else {
                copied_image()
            }
        });
        assert_eq!(attempts, 2);
        assert!(matches!(
            updates.as_slice(),
            [MenuInput::LabImport {
                update: ImportUpdate::Pending(..),
                ..
            }]
        ));
    }

    #[test]
    fn persistently_busy_clipboard_ends_with_one_missing_image_notice() {
        let mut attempts = 0;
        let updates = watch_first_outside_observation(10, 11, || {
            attempts += 1;
            Err(clipboard::ClipboardError::Open)
        });
        assert_eq!(attempts, 5);
        assert!(matches!(
            updates.as_slice(),
            [MenuInput::LabImport {
                update: ImportUpdate::ReturnedWithoutImage,
                ..
            }]
        ));
    }

    pub(in crate::app) fn compass_on_return(text: &str) -> Vec<MenuInput> {
        use futures::FutureExt as _;
        let dir = tempfile::tempdir().unwrap();
        let (job, rx) = test_job(Arc::new(LabFiles::new(dir.path())));
        let app = gpui::TestAppContext::single();
        let mut observations = [(false, 11), (true, 12)].into_iter();
        assert!(
            job.watch(
                app.background_executor(),
                None,
                || observations.next().unwrap(),
                copied_image,
                || Ok((12, Some(text.into()))),
            )
            .now_or_never()
            .is_none()
        );
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn last_poll_on_return_captures_image_copied_after_outside_observation() {
        let updates = watch_first_outside_observation(10, 11, copied_image);
        assert!(
            matches!(
                updates.as_slice(),
                [MenuInput::LabImport {
                    update: ImportUpdate::Pending(..),
                    ..
                }]
            ),
            "last copy was missed"
        );
    }

    pub(in crate::app) async fn watch_copied_image(job: &ImportJob, executor: &BackgroundExecutor) {
        let mut observations = [(false, 11), (true, 11)].into_iter();
        job.watch(
            executor,
            None,
            || observations.next().unwrap(),
            copied_image,
            || unreachable!(),
        )
        .await;
    }

    #[test]
    fn raw_clipboard_image_preserves_both_live_files_until_confirmed() {
        use futures::FutureExt as _;
        let dir = tempfile::tempdir().unwrap();
        let files = Arc::new(LabFiles::new(dir.path()));
        let old = png([255, 0, 0, 255]);
        save_atomic_bytes(&files.image, &old).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();
        let (job, rx) = test_job(files.clone());
        let app = gpui::TestAppContext::single();
        let mut watch = pin!(watch_copied_image(&job, app.background_executor()));
        let result = watch.as_mut().now_or_never();
        assert_eq!(
            fs::read(&files.image).unwrap(),
            old,
            "live image overwritten"
        );
        assert_eq!(
            fs::read_to_string(&files.compass).unwrap(),
            compass_json("Normal")
        );
        assert!(result.is_none());
        assert_image_copied(&rx);
        let MenuInput::LabImport {
            update: ImportUpdate::Pending(_, confirm, None),
            ..
        } = rx.try_recv().unwrap()
        else {
            panic!("missing preview")
        };
        confirm.send(()).unwrap();
        assert!(watch.as_mut().now_or_never().is_some());
        assert_eq!(fs::read(&files.image).unwrap(), png([0, 0, 255, 255]));
        assert!(!files.compass.exists());
    }

    #[test]
    fn revoked_token_blocks_a_late_confirmation() {
        use futures::FutureExt as _;
        let dir = tempfile::tempdir().unwrap();
        let files = Arc::new(LabFiles::new(dir.path()));
        let (job, rx) = test_job(files.clone());
        let app = gpui::TestAppContext::single();
        let mut watch = pin!(watch_copied_image(&job, app.background_executor()));
        assert!(watch.as_mut().now_or_never().is_none());
        assert_image_copied(&rx);
        let MenuInput::LabImport {
            update: ImportUpdate::Pending(_, confirm, None),
            ..
        } = rx.try_recv().unwrap()
        else {
            panic!("missing preview")
        };
        files.set_import_token(2);
        confirm.send(()).unwrap();
        assert!(watch.as_mut().now_or_never().is_some());
        assert!(!files.image.exists());
        assert!(rx.is_empty());
    }

    #[test]
    fn a_copied_link_is_handed_over_and_the_opened_json_completes_the_import() {
        let dir = tempfile::tempdir().unwrap();
        let files = Arc::new(LabFiles::new(dir.path()));
        let (job, rx) = test_job(files.clone());
        let app = gpui::TestAppContext::single();
        const URL: &str = "https://www.poelab.com/layout.json";
        let mut observations = [(false, 11), (false, 12), (false, 13)].into_iter();
        let mut copies = [(12, format!(" {URL}\n")), (13, compass_json("Cruel"))].into_iter();
        futures::executor::block_on(job.watch(
            app.background_executor(),
            None,
            || observations.next().unwrap(),
            copied_image,
            || {
                let (sequence, text) = copies.next().unwrap();
                Ok((sequence, Some(text)))
            },
        ));
        assert_image_copied(&rx);
        assert!(matches!(
            rx.try_recv().unwrap(),
            MenuInput::LabImport {
                update: ImportUpdate::CompassFailed(CompassFailure::LinkOnly(url)),
                ..
            } if url == URL
        ));
        assert!(matches!(
            rx.try_recv().unwrap(),
            MenuInput::LabImport {
                update: ImportUpdate::Saved(_),
                ..
            }
        ));
        assert_eq!(fs::read(&files.image).unwrap(), png([0, 0, 255, 255]));
        assert_eq!(files.load().compass.unwrap().difficulty, "Cruel");
    }

    #[test]
    fn compass_copied_on_return_commits_the_staged_pair() {
        let dir = tempfile::tempdir().unwrap();
        let files = Arc::new(LabFiles::new(dir.path()));
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();
        let (job, rx) = test_job(files.clone());
        let app = gpui::TestAppContext::single();
        let mut observations = [(false, 11), (true, 12)].into_iter();
        futures::executor::block_on(job.watch(
            app.background_executor(),
            None,
            || observations.next().unwrap(),
            copied_image,
            || {
                assert_eq!(files.load().compass.unwrap().difficulty, "Normal");
                Ok((12, Some(compass_json("Cruel"))))
            },
        ));
        assert_image_copied(&rx);
        assert!(matches!(
            rx.try_recv().unwrap(),
            MenuInput::LabImport {
                update: ImportUpdate::Saved(_),
                ..
            }
        ));
        assert_eq!(fs::read(&files.image).unwrap(), png([0, 0, 255, 255]));
        assert_eq!(files.load().compass.unwrap().difficulty, "Cruel");
    }

    pub(in crate::app) fn watch_first_outside_observation(
        sequence: u32,
        returned: u32,
        read_image: impl FnMut() -> Result<
            (u32, Option<clipboard::ClipboardImage>),
            clipboard::ClipboardError,
        >,
    ) -> Vec<MenuInput> {
        let dir = tempfile::tempdir().unwrap();
        let app = gpui::TestAppContext::builder().with_seed(21).build();
        let (job, rx) = test_job(Arc::new(LabFiles::new(dir.path())));
        let mut observations = [(false, sequence), (true, returned)]
            .into_iter()
            .chain(std::iter::repeat_n((true, returned), 5));
        use futures::FutureExt as _;
        let _ = job
            .watch(
                app.background_executor(),
                None,
                || observations.next().unwrap(),
                read_image,
                || unreachable!(),
            )
            .now_or_never();
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn first_outside_observation_imports_image_copied_after_launch() {
        let updates = watch_first_outside_observation(11, 11, || {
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
            [
                MenuInput::LabImport {
                    token: 1,
                    update: ImportUpdate::ImageCopied
                },
                MenuInput::LabImport {
                    token: 1,
                    update: ImportUpdate::Pending(..),
                }
            ]
        ));
    }

    #[test]
    fn returning_with_an_unchanged_clipboard_reports_the_missing_image() {
        let updates = watch_first_outside_observation(10, 10, || {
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
            files.publish(staged, None).unwrap();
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
        assert!(files.publish(staged, None).is_err());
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
        assert!(files.publish(staged, None).is_err());
        drop(locked);
        assert_eq!(fs::read(&files.image).unwrap(), original_png);
        assert_eq!(
            fs::read(&files.compass).unwrap(),
            original_compass.as_bytes()
        );
        assert!(!files.compass.with_extension("json.bak").exists());
    }

    #[test]
    fn load_recovers_compass_backup_after_interrupted_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        let backup = files.compass.with_extension("json.bak");
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&backup, compass_json("Normal").as_bytes()).unwrap();

        let assets = files.load();
        assert_eq!(
            assets.compass.map(|compass| compass.difficulty),
            Some("Normal".into())
        );
        assert_eq!(
            fs::read_to_string(&files.compass).unwrap(),
            compass_json("Normal")
        );
        assert!(!backup.exists());
    }

    #[test]
    fn load_discards_legacy_compass_backup_older_than_layout() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        let backup = files.compass.with_extension("json.bak");
        save_atomic_bytes(&backup, compass_json("Normal").as_bytes()).unwrap();
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        fs::File::options()
            .write(true)
            .open(&backup)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();

        let assets = files.load();
        assert!(assets.image.is_some());
        assert_eq!(assets.compass.map(|compass| compass.difficulty), None);
        assert!(!files.compass.exists());
        assert!(!backup.exists());
    }

    #[test]
    fn load_keeps_only_committed_image_when_compass_recovery_fails() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&files.pending_image, &png([0, 0, 255, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Cruel").as_bytes()).unwrap();
        fs::create_dir(&files.previous_compass).unwrap();

        let assets = files.load();
        assert_eq!(
            assets.image.as_ref().and_then(|image| image.as_bytes(0)),
            Some([0, 0, 255, 255].as_slice())
        );
        assert!(assets.compass.is_none());
        assert!(files.pending_image.exists());
    }

    #[test]
    fn load_rolls_back_uncommitted_compass_with_or_without_an_original() {
        for had_compass in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let files = LabFiles::new(dir.path());
            save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
            if had_compass {
                save_atomic_bytes(&files.previous_compass, compass_json("Normal").as_bytes())
                    .unwrap();
            }
            save_atomic_bytes(&files.pending_image, &png([0, 0, 255, 255])).unwrap();
            save_atomic_bytes(&files.compass, compass_json("Cruel").as_bytes()).unwrap();

            let assets = files.load();
            assert_eq!(
                assets.image.unwrap().as_bytes(0).unwrap(),
                &[0, 0, 255, 255]
            );
            assert_eq!(
                assets.compass.map(|compass| compass.difficulty),
                had_compass.then(|| "Normal".to_owned())
            );
            assert!(!files.pending_image.exists());
            assert!(!files.previous_compass.exists());
        }
    }

    #[test]
    fn load_keeps_committed_pair_then_image_only_despite_old_backups() {
        let dir = tempfile::tempdir().unwrap();
        let files = LabFiles::new(dir.path());
        save_atomic_bytes(&files.image, &png([255, 0, 0, 255])).unwrap();
        save_atomic_bytes(&files.compass, compass_json("Normal").as_bytes()).unwrap();
        let backup = files.compass.with_extension("json.bak");
        save_atomic_bytes(&backup, compass_json("Cruel").as_bytes()).unwrap();
        assert_eq!(files.load().compass.unwrap().difficulty, "Normal");

        let image = stage(&files.image, &png([0, 0, 255, 255])).unwrap();
        let compass = stage(&files.compass, compass_json("Merciless").as_bytes()).unwrap();
        {
            let _disk = files.lock_for_import(0).unwrap();
            files.publish(image, Some(compass)).unwrap();
        }
        let assets = files.load();
        assert_eq!(
            assets.image.unwrap().as_bytes(0).unwrap(),
            &[255, 0, 0, 255]
        );
        assert_eq!(assets.compass.unwrap().difficulty, "Merciless");
        assert!(!backup.exists());
        assert!(!files.previous_compass.exists());
        assert!(!files.pending_image.exists());

        let image = stage(&files.image, &png([0, 255, 0, 255])).unwrap();
        {
            let _disk = files.lock_for_import(0).unwrap();
            files.publish(image, None).unwrap();
        }
        save_atomic_bytes(
            &files.previous_compass,
            compass_json("Merciless").as_bytes(),
        )
        .unwrap();
        let assets = files.load();
        assert_eq!(
            assets.image.unwrap().as_bytes(0).unwrap(),
            &[0, 255, 0, 255]
        );
        assert!(assets.compass.is_none());
    }
}
