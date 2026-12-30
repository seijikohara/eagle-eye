//! The login item that starts the app when the user logs in.
//!
//! macOS keeps the state, and the user can change it in the System Settings.
//! The app therefore reads the state when it needs it, and never saves it.

use objc2_foundation::NSBundle;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

/// Whether macOS starts the app when the user logs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    On,
    /// The login item needs an approval in the System Settings. Only the user can
    /// give it.
    Blocked,
}

/// The functions of macOS for a login item. The tests replace them, because a
/// test must not change the login items of the user.
pub trait LoginItem {
    fn status(&self) -> Status;

    /// Adds the login item.
    ///
    /// # Errors
    ///
    /// Returns a text for the user if macOS rejects the login item.
    fn register(&self) -> Result<(), String>;

    /// Removes the login item.
    ///
    /// # Errors
    ///
    /// Returns a text for the user if macOS keeps the login item.
    fn unregister(&self) -> Result<(), String>;

    /// Opens the page of the System Settings with the login items.
    fn show_system_settings(&self);
}

/// Changes whether macOS starts the app when the user logs in.
///
/// The app cannot enable a blocked login item, so the function shows the System
/// Settings to the user instead.
///
/// # Errors
///
/// Returns a text for the user if macOS does not change the login item.
pub fn change(item: &dyn LoginItem, is_enabled: bool) -> Result<(), String> {
    match (item.status(), is_enabled) {
        (Status::Off, true) => item.register(),
        (Status::Blocked, true) => {
            item.show_system_settings();
            Ok(())
        }
        (Status::On | Status::Blocked, false) => item.unregister(),
        (Status::On, true) | (Status::Off, false) => Ok(()),
    }
}

/// The login item of this app.
///
/// An executable outside an app bundle has no login item, so a test or a build
/// of a developer cannot add one.
#[derive(Clone, Copy, Debug)]
pub struct MainApp;

impl LoginItem for MainApp {
    fn status(&self) -> Status {
        if !is_in_bundle() {
            return Status::Off;
        }
        // SAFETY: The methods have no preconditions.
        let status = unsafe { SMAppService::mainAppService().status() };
        match status {
            SMAppServiceStatus::Enabled => Status::On,
            SMAppServiceStatus::RequiresApproval => Status::Blocked,
            // macOS reports `NotFound` until the first registration.
            _ => Status::Off,
        }
    }

    fn register(&self) -> Result<(), String> {
        if !is_in_bundle() {
            return Err("Only the app bundle can start at login.".to_owned());
        }
        // SAFETY: The methods have no preconditions.
        unsafe { SMAppService::mainAppService().registerAndReturnError() }
            .map_err(|error| error.localizedDescription().to_string())
    }

    fn unregister(&self) -> Result<(), String> {
        // SAFETY: The methods have no preconditions.
        unsafe { SMAppService::mainAppService().unregisterAndReturnError() }
            .map_err(|error| error.localizedDescription().to_string())
    }

    fn show_system_settings(&self) {
        // SAFETY: The method has no preconditions.
        unsafe { SMAppService::openSystemSettingsLoginItems() }
    }
}

fn is_in_bundle() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// A login item that exists only in a test.
#[cfg(test)]
pub mod fake {
    use std::cell::{Cell, RefCell};

    use super::{LoginItem, Status};

    #[derive(Debug, Default)]
    pub struct FakeLoginItem {
        pub status: Cell<Status>,
        /// The error of the next changes.
        pub error: Option<&'static str>,
        pub calls: RefCell<Vec<&'static str>>,
    }

    impl FakeLoginItem {
        pub fn new(status: Status) -> Self {
            Self {
                status: Cell::new(status),
                ..Self::default()
            }
        }

        fn change(&self, call: &'static str, status: Status) -> Result<(), String> {
            self.calls.borrow_mut().push(call);
            match self.error {
                Some(error) => Err(error.to_owned()),
                None => {
                    self.status.set(status);
                    Ok(())
                }
            }
        }
    }

    impl LoginItem for FakeLoginItem {
        fn status(&self) -> Status {
            self.status.get()
        }

        fn register(&self) -> Result<(), String> {
            self.change("register", Status::On)
        }

        fn unregister(&self) -> Result<(), String> {
            self.change("unregister", Status::Off)
        }

        fn show_system_settings(&self) {
            self.calls.borrow_mut().push("show_system_settings");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fake::FakeLoginItem, *};

    #[test]
    fn a_change_depends_on_the_status() {
        let cases: [(Status, bool, &[&str], Status); 6] = [
            (Status::Off, true, &["register"], Status::On),
            (Status::Off, false, &[], Status::Off),
            (Status::On, true, &[], Status::On),
            (Status::On, false, &["unregister"], Status::Off),
            (
                Status::Blocked,
                true,
                &["show_system_settings"],
                Status::Blocked,
            ),
            (Status::Blocked, false, &["unregister"], Status::Off),
        ];
        for (before, is_enabled, calls, after) in cases {
            let item = FakeLoginItem::new(before);
            assert_eq!(change(&item, is_enabled), Ok(()));
            assert_eq!(*item.calls.borrow(), calls, "{before:?} {is_enabled}");
            assert_eq!(item.status(), after, "{before:?} {is_enabled}");
        }
    }

    #[test]
    fn an_executable_outside_a_bundle_has_no_login_item() {
        assert_eq!(MainApp.status(), Status::Off);
        assert!(change(&MainApp, true).is_err());
        assert_eq!(change(&MainApp, false), Ok(()));
    }
}
