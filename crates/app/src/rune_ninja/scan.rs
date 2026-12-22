use exile_core::{
    detect::Image,
    rune_ninja::{OcrLanguage, RuneshapeGeometry, ScannedRow, scan_rows},
};
use exile_platform::ocr::OcrEngineCache;
pub struct RuneNinjaScanOutput {
    pub rows: Vec<ScannedRow>,
    pub scroll_offset: u32,
    pub debug: Option<DebugScan>,
}
pub struct DebugScan {
    pub images: Vec<Image>,
    pub elapsed_ms: u64,
}
pub fn run_ocr_scan(
    captured: Image,
    client_height: u32,
    controller_mode: bool,
    debug: bool,
    lang: OcrLanguage,
    ocr: &OcrEngineCache,
) -> Result<RuneNinjaScanOutput, String> {
    let mut debug = debug.then(|| (std::time::Instant::now(), Vec::new()));
    let scroll_offset = if controller_mode {
        0
    } else {
        RuneshapeGeometry::scroll_offset(&captured, client_height)
    };
    let rows = ocr
        .with_engine(lang, |engine| {
            scan_rows(
                &captured,
                client_height,
                controller_mode,
                scroll_offset,
                debug.as_mut().map(|(_, images)| images),
                |image| engine.recognize(image),
            )
        })
        .map_err(|e| e.to_string())?;
    let debug = debug.map(|(start, mut images)| {
        if rows.is_empty() {
            images.push(captured);
        }
        DebugScan {
            images,
            elapsed_ms: start.elapsed().as_millis() as u64,
        }
    });
    Ok(RuneNinjaScanOutput {
        rows,
        scroll_offset,
        debug,
    })
}
