//! 사용자 파일의 위치. 환경 변수 변경은 시작할 때 한 번만 읽는다.
use std::{env, fs, io, path::PathBuf};

pub struct AppDirs {
    pub home: PathBuf,
    pub state: PathBuf,
    pub slots: PathBuf,
    pub calibration_file: PathBuf,
    pub calibration_dir: PathBuf,
    pub logs: PathBuf,
    pub settings_file: PathBuf,
    pub search_strings_file: PathBuf,
    pub user_guide: PathBuf,
    pub guide_copies_file: PathBuf,
}

impl AppDirs {
    pub fn resolve() -> anyhow::Result<AppDirs> {
        let env_home = env::var_os("EXILE_GPUI_HOME");
        let appdata = env::var_os("APPDATA");
        let home = exile_core::paths::app_home(env_home.as_deref(), appdata.as_deref())
            .ok_or_else(|| anyhow::anyhow!("EXILE_GPUI_HOME 또는 APPDATA가 필요합니다"))?;
        Ok(Self {
            state: home.join("state"),
            slots: home.join("state").join("slots"),
            calibration_file: home.join("state").join("calibration.json"),
            calibration_dir: home.join("state").join("calibration"),
            logs: home.join("logs"),
            settings_file: home.join("settings.toml"),
            search_strings_file: home.join("search_strings.toml"),
            user_guide: home.join("guide"),
            guide_copies_file: home.join("state").join("guide_copies.json"),
            home,
        })
    }

    /// 설정이나 상태 파일은 만들거나 덮어쓰지 않는다.
    pub fn ensure(&self) -> io::Result<()> {
        for dir in [
            &self.home,
            &self.state,
            &self.slots,
            &self.calibration_dir,
            &self.logs,
            &self.user_guide,
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}
