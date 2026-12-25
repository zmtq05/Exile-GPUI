use exile_core::{
    detect::Image,
    rune_ninja::{OcrLanguage, RewardNames, ScannedList, ScannedRow, scan_rows},
};
use exile_platform::ocr::OcrEngineCache;
pub struct RuneNinjaScanOutput {
    pub rows: Vec<ScannedRow>,
    pub first_row: Option<i32>,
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
    names: RewardNames<'_>,
) -> Result<RuneNinjaScanOutput, String> {
    let mut debug = debug.then(|| (std::time::Instant::now(), Vec::new()));
    let ScannedList { first_row, rows } = ocr
        .with_engine(lang, |engine| {
            scan_rows(
                &captured,
                client_height,
                controller_mode,
                debug.as_mut().map(|(_, images)| images),
                names,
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
        first_row,
        debug,
    })
}
