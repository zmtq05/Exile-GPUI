use exile_core::{
    detect::Image,
    rune_ninja::{OcrLanguage, ScannedRow, scan_rows},
};
use exile_platform::ocr::OcrEngineCache;
pub struct RuneNinjaScanOutput {
    pub rows: Vec<ScannedRow>,
    pub full_capture: Image,
    pub elapsed_ms: u64,
}
pub fn run_ocr_scan(
    captured: Image,
    client_height: u32,
    controller_mode: bool,
    lang: OcrLanguage,
    ocr: &OcrEngineCache,
) -> Result<RuneNinjaScanOutput, String> {
    let start = std::time::Instant::now();
    let rows = ocr
        .with_engine(lang, |engine| {
            scan_rows(&captured, client_height, controller_mode, |image| {
                engine.recognize(image)
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(RuneNinjaScanOutput {
        rows,
        full_capture: captured,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}
