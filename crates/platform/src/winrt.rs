use std::cell::OnceCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::OnceLock;
use windows::Win32::{
    Foundation::{CO_E_NOTINITIALIZED, RPC_E_CHANGED_MODE},
    System::{
        Com::{CoDecrementMTAUsage, CoIncrementMTAUsage},
        WinRT::{RO_INIT_MULTITHREADED, RO_INIT_TYPE, RoInitialize, RoUninitialize},
    },
};

struct Apartment(PhantomData<Rc<()>>);

impl Apartment {
    fn new(mode: RO_INIT_TYPE) -> windows::core::Result<Self> {
        // SAFETY: 호출 스레드만 초기화한다. 성공한 호출의 해제 권한은 다른 스레드로 보낼 수 없다.
        unsafe { RoInitialize(mode) }?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: 이 스레드에서 RoInitialize가 성공할 때마다 가드 하나가 생긴다.
        unsafe { RoUninitialize() };
    }
}

fn keep_mta_alive() -> windows::core::Result<()> {
    static MTA: OnceLock<()> = OnceLock::new();
    if MTA.get().is_none() {
        // SAFETY: 캡처 작업과 전역 팩터리가 마지막 작업 스레드보다 오래 살 수 있어
        // 프로세스 종료까지 MTA 사용권 하나를 유지한다.
        let cookie = unsafe { CoIncrementMTAUsage() }?;
        if MTA.set(()).is_err() {
            // SAFETY: 다른 스레드가 먼저 등록했으므로 이번 호출의 사용권만 돌려준다.
            unsafe { CoDecrementMTAUsage(cookie) }?;
        }
    }
    Ok(())
}

pub(crate) fn initialize() -> windows::core::Result<()> {
    keep_mta_alive()?;
    thread_local! {
        static APARTMENT: OnceCell<Apartment> = const { OnceCell::new() };
    }
    APARTMENT
        .try_with(|slot| {
            if slot.get().is_none() {
                match Apartment::new(RO_INIT_MULTITHREADED) {
                    Ok(apartment) => {
                        let _ = slot.set(apartment);
                    }
                    Err(error) if error.code() == RPC_E_CHANGED_MODE => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        })
        .map_err(|_| windows::core::Error::from_hresult(CO_E_NOTINITIALIZED))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc;

    #[test]
    fn an_existing_sta_remains_owned_by_its_caller() {
        use windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED;
        std::thread::spawn(|| {
            let sta = Apartment::new(RO_INIT_SINGLETHREADED).unwrap();
            initialize().unwrap();
            let error = Apartment::new(RO_INIT_MULTITHREADED).err().unwrap();
            assert_eq!(error.code(), RPC_E_CHANGED_MODE);
            drop(sta);
            initialize().unwrap();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn initialization_during_thread_teardown_returns_an_error_without_panicking() {
        struct LateCall(mpsc::Sender<bool>);
        impl Drop for LateCall {
            fn drop(&mut self) {
                let result = std::panic::catch_unwind(initialize);
                let _ = self
                    .0
                    .send(matches!(result, Ok(Err(e)) if e.code() == CO_E_NOTINITIALIZED));
            }
        }
        thread_local! {
            static LATE: RefCell<Option<LateCall>> = const { RefCell::new(None) };
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            LATE.with(|slot| *slot.borrow_mut() = Some(LateCall(tx)));
            initialize().unwrap();
            initialize().unwrap();
        })
        .join()
        .unwrap();
        assert!(rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
    }
}
