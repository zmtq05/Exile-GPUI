use std::sync::LazyLock;
use windows::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::{
        Com::CoIncrementMTAUsage,
        WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
};
struct Apartment(bool);
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: 같은 스레드의 성공한 RoInitialize 호출과 짝을 이룬다.
            unsafe {
                RoUninitialize();
            }
        }
    }
}

pub(crate) fn initialize() -> windows::core::Result<()> {
    // 스레드별 RoUninitialize 뒤에도 비동기 캡처 작업과 프로세스 전역 WinRT 팩터리 캐시가 남을 수 있다.
    // MTA 사용 횟수를 한 번 올리고 의도적으로 내리지 않아 프로세스 종료까지 런타임 수명을 유지한다.
    // SAFETY: 프로세스 수명 동안 MTA 사용권을 유지한다.
    static MTA: LazyLock<Result<(), windows::core::Error>> =
        LazyLock::new(|| unsafe { CoIncrementMTAUsage() }.map(|_| ()));
    MTA.as_ref().map_err(Clone::clone)?;
    thread_local! {
        static APARTMENT: Result<Apartment, windows::core::Error> =
            // SAFETY: 스레드별로 한 번 호출하고 성공한 경우에만 Drop에서 해제한다.
            match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
                Ok(()) => Ok(Apartment(true)),
                Err(error) if error.code() == RPC_E_CHANGED_MODE => Ok(Apartment(false)),
                Err(error) => Err(error),
            };
    }
    APARTMENT.with(|result| result.as_ref().map(|_| ()).map_err(Clone::clone))
}
