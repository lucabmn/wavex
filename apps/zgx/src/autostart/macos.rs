#[derive(Clone, Copy, PartialEq)]
enum Status {
    Missing,
    Absent,
    Enabled,
    Approval,
}

impl Status {
    fn on(self) -> bool {
        self == Self::Enabled
    }
}

// System Settings can disable a registered item. Do not unregister and
// re-register to bypass that decision, even on an explicit request.
fn change(status: Status, on: bool, write: impl FnOnce(bool) -> Option<Status>) -> Result<bool, String> {
    if status == Status::Missing {
        return Err("unavailable".into());
    }
    if status.on() == on {
        return Ok(on);
    }
    if status == Status::Approval || write(on) != Some(if on { Status::Enabled } else { Status::Absent }) {
        return Err("refused".into());
    }
    Ok(on)
}

#[cfg(not(test))]
fn service(request: Option<bool>) -> Status {
    if !super::packaged(crate::dev::ON, crate::about::APP_VERSION) {
        return Status::Missing;
    }
    unsafe extern "C" {
        fn wavex_login_item(request: i32) -> i32;
    }
    // The bridge reads the bundled SMAppService and returns its status after
    // an optional register/unregister. No pointer crosses the boundary.
    match unsafe { wavex_login_item(request.map(i32::from).unwrap_or(-1)) } {
        0 => Status::Absent,
        1 => Status::Enabled,
        2 => Status::Approval,
        _ => Status::Missing,
    }
}

#[cfg(not(test))]
pub(super) fn available() -> bool {
    service(None) != Status::Missing
}

#[cfg(not(test))]
pub(super) fn is_on() -> bool {
    service(None).on()
}

#[cfg(not(test))]
pub(super) fn turn(on: bool) -> Result<bool, String> {
    change(service(None), on, |on| Some(service(Some(on))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_and_unregister_read_back_the_system_answer() {
        let mut state = Status::Absent;
        assert_eq!(change(state, true, |on| {
            assert!(on);
            state = Status::Enabled;
            Some(state)
        }), Ok(true));
        assert_eq!(change(state, true, |_| panic!("already enabled")), Ok(true));
        assert_eq!(change(state, false, |on| {
            assert!(!on);
            Some(Status::Absent)
        }), Ok(false));
        assert!(change(Status::Absent, true, |_| None).is_err());
        assert!(change(Status::Absent, true, |_| Some(Status::Approval)).is_err());
    }

    #[test]
    fn never_reset_a_system_disable_or_register_a_missing_helper() {
        for status in [Status::Approval, Status::Missing] {
            assert!(!status.on());
            assert!(change(status, true, |_| panic!("must not re-register")).is_err());
        }
    }
}
