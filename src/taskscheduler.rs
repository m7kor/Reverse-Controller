//! The logon task, through the interface Windows documents.
//!
//! A task that starts a program when somebody signs in is made through the
//! Task Scheduler's own interface, which is what the installers of finished
//! programs use. Nothing is run from a command line, so the path of the
//! program cannot be read as anything other than a path.

use windows::core::{Interface, BSTR, VARIANT};
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::{
    IAction, IExecAction, ILogonTrigger, IRegisteredTask, ITaskDefinition, ITaskFolder,
    ITaskService, TaskScheduler, TASK_ACTION_EXEC, TASK_CREATE_OR_UPDATE,
    TASK_LOGON_INTERACTIVE_TOKEN, TASK_RUNLEVEL_HIGHEST, TASK_TRIGGER_LOGON,
};

use crate::com::Apartment;

/// The name of the task that starts this program at sign-in.
const LEGACY_TASK: &str = "ControllerCompanionRust";
fn task_name() -> Result<String, String> {
    crate::file_security::current_user_sid()
        .map(|sid| format!("ReverseController-{sid}"))
        .ok_or_else(|| "could not identify the task owner".into())
}
fn legacy_task_names() -> Result<[String; 2], String> {
    let sid = crate::file_security::current_user_sid()
        .ok_or_else(|| "could not identify the legacy task owner".to_string())?;
    Ok([LEGACY_TASK.to_string(), format!("{LEGACY_TASK}-{sid}")])
}

unsafe fn task_is_current_user(task: &IRegisteredTask) -> Result<bool, String> {
    let mut user = BSTR::new();
    task.Definition()
        .and_then(|d| d.Principal())
        .and_then(|p| p.UserId(&mut user))
        .map_err(|e| format!("could not inspect logon task owner: {e}"))?;
    let owner = user.to_string();
    let sid = if owner.starts_with("S-1-") {
        Some(owner)
    } else {
        crate::file_security::account_sid(&owner)
    };
    let current = crate::file_security::current_user_sid()
        .ok_or_else(|| "could not determine the current task owner".to_string())?;
    Ok(sid.as_deref() == Some(current.as_str()))
}

unsafe fn remove_owned_legacy(folder: &ITaskFolder) -> Result<(), String> {
    for name in legacy_task_names()? {
        match folder.GetTask(&BSTR::from(&name)) {
            Ok(task) => {
                if task_is_current_user(&task)? {
                    folder
                        .DeleteTask(&BSTR::from(&name), 0)
                        .map_err(|e| format!("could not migrate old logon task: {e}"))?;
                } else if name != LEGACY_TASK {
                    return Err(format!(
                    "legacy logon task {name} has an unexpected principal; leaving it untouched"
                ));
                }
            }
            Err(error) if error.code().0 == NOT_FOUND => {}
            Err(error) => {
                return Err(format!(
                    "could not inspect existing legacy logon task: {error}"
                ));
            }
        }
    }
    Ok(())
}

/// The error Windows gives when there is no task with that name.
const NOT_FOUND: i32 = 0x8007_0002u32 as i32;

/// Open the task scheduler and hand back the folder that holds the tasks.
unsafe fn service_and_folder() -> Result<(ITaskService, ITaskFolder), String> {
    let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
        .map_err(|error| format!("the task scheduler could not be reached ({error})"))?;
    // The four values are the machine, the user, the domain and the
    // password. An empty value each means "this machine, whoever is
    // signed in".
    service
        .Connect(
            &VARIANT::default(),
            &VARIANT::default(),
            &VARIANT::default(),
            &VARIANT::default(),
        )
        .map_err(|error| format!("the task scheduler could not be reached ({error})"))?;
    let folder: ITaskFolder = service
        .GetFolder(&BSTR::from("\\"))
        .map_err(|error| format!("the task folder could not be opened ({error})"))?;
    Ok((service, folder))
}

/// An inaccessible Task Scheduler is not the same as a missing task.
/// The startup reconciler must know the difference to avoid duplicate entries.
pub fn exists_checked() -> Result<bool, String> {
    let _apartment = Apartment::start()?;
    unsafe {
        let (_service, folder) = service_and_folder()?;
        let name = task_name()?;
        match folder.GetTask(&BSTR::from(name)) {
            Ok(task) => task_is_current_user(&task),
            Err(error) if error.code().0 == NOT_FOUND => {
                // Old releases registered a different name for the same
                // user's scheduled task. Preserve its startup ownership
                // until migration and avoid registering a competing HKCU Run.
                for legacy in legacy_task_names()? {
                    match folder.GetTask(&BSTR::from(&legacy)) {
                        Ok(task) if task_is_current_user(&task)? => return Ok(true),
                        Ok(_) if legacy == LEGACY_TASK => {} // another account's old task
                        Ok(_) => {
                            return Err(
                                "existing legacy task for this SID has another principal".into()
                            )
                        }
                        Err(error) if error.code().0 == NOT_FOUND => {}
                        Err(error) => return Err(format!("legacy task check failed: {error}")),
                    }
                }
                Ok(false)
            }
            Err(error) => Err(format!("the logon task could not be inspected ({error})")),
        }
    }
}

#[allow(dead_code)]
pub fn exists() -> bool {
    exists_checked().unwrap_or(false)
}

/// Remove the logon task, if there is one.
///
/// Removing a task needs administrator rights, and a task that is not there
/// is not a problem, so both are reported as success.
pub fn remove() -> Result<(), String> {
    if crate::file_security::is_different_user_than_session() {
        return Err(
            "cannot remove a logon task while running under a different administrator account than the signed-in session user"
                .into(),
        );
    }
    let _apartment = Apartment::start()?;
    unsafe {
        let (_service, folder) = service_and_folder()?;
        remove_owned_legacy(&folder)?;
        match folder.DeleteTask(&BSTR::from(task_name()?), 0) {
            Ok(()) => Ok(()),
            Err(error) if error.code().0 == NOT_FOUND => Ok(()),
            Err(error) => Err(format!("the logon task could not be removed ({error})")),
        }
    }
}

/// Register the logon task that starts this program at sign-in.
///
/// The task runs with the highest rights the signed-in user has, for that
/// user, and runs for as long as the user is signed in. The program to run
/// is given as a path, not as a command line.
pub fn install(exe_path: &str) -> Result<(), String> {
    if crate::file_security::is_different_user_than_session() {
        return Err(
            "cannot register a logon task while running under a different administrator account than the signed-in session user"
                .into(),
        );
    }
    let _apartment = Apartment::start()?;
    unsafe {
        let (service, folder) = service_and_folder()?;
        let definition: ITaskDefinition = service
            .NewTask(0)
            .map_err(|error| format!("the task could not be made ({error})"))?;

        // Windows' own defaults for a new task are meant for maintenance
        // jobs: it is not started while on battery, it is stopped when the
        // machine switches to battery, and it is ended after three days.
        // This task is the program's own start-up, so none of that applies.
        let settings = definition
            .Settings()
            .map_err(|error| format!("the task settings could not be read ({error})"))?;
        settings
            .SetDisallowStartIfOnBatteries(VARIANT_BOOL::from(false))
            .map_err(|error| format!("the task could not be allowed on battery ({error})"))?;
        settings
            .SetStopIfGoingOnBatteries(VARIANT_BOOL::from(false))
            .map_err(|error| format!("the task could not be kept on battery ({error})"))?;
        settings
            .SetExecutionTimeLimit(&BSTR::from("PT0S"))
            .map_err(|error| format!("the task could not be given no time limit ({error})"))?;

        // Run with the highest rights the user has, so the program starts
        // the same way whether it is signed in as an administrator or not.
        let owner_sid = crate::file_security::current_user_sid()
            .ok_or_else(|| "could not identify the signed-in task owner".to_string())?;
        let principal = definition
            .Principal()
            .map_err(|error| format!("the task's owner could not be read ({error})"))?;
        principal
            .SetUserId(&BSTR::from(&owner_sid))
            .map_err(|error| format!("the task owner could not be assigned ({error})"))?;
        principal
            .SetRunLevel(TASK_RUNLEVEL_HIGHEST)
            .map_err(|error| {
                format!("the task could not be made to run with the highest rights ({error})")
            })?;

        // At sign-in, for the user who registers the task.
        let trigger = definition
            .Triggers()
            .map_err(|error| format!("the task triggers could not be read ({error})"))?
            .Create(TASK_TRIGGER_LOGON)
            .map_err(|error| format!("the task trigger could not be made ({error})"))?;
        trigger
            .cast::<ILogonTrigger>()
            .map_err(|error| format!("the logon trigger is invalid ({error})"))?
            .SetUserId(&BSTR::from(&owner_sid))
            .map_err(|error| format!("the logon trigger owner could not be set ({error})"))?;

        // What the task runs.
        let action: IAction = definition
            .Actions()
            .map_err(|error| format!("the task actions could not be read ({error})"))?
            .Create(TASK_ACTION_EXEC)
            .map_err(|error| format!("the task action could not be made ({error})"))?;
        let action = action
            .cast::<IExecAction>()
            .map_err(|error| format!("the task action could not be made ({error})"))?;
        action
            .SetPath(&BSTR::from(exe_path))
            .map_err(|error| format!("the path of the program could not be set ({error})"))?;
        action
            .SetArguments(&BSTR::from("--autostart"))
            .map_err(|error| format!("the arguments of the task could not be set ({error})"))?;

        folder
            .RegisterTaskDefinition(
                &BSTR::from(task_name()?),
                &definition,
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::default(),
                &VARIANT::default(),
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::default(),
            )
            .map_err(|error| format!("the logon task could not be registered ({error})"))?;
        // Only retire the old task after Windows has confirmed the new task
        // exists. A registration failure must never disable a user's startup.
        remove_owned_legacy(&folder)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a Windows session with Task Scheduler access; read-only"]
    fn the_task_scheduler_can_be_reached_without_special_rights() {
        // Reading the tasks and taking away one that is not there both work
        // without any special rights, which shows the scheduler itself can
        // be talked to.
        let _apartment = Apartment::start().expect("COM is available");
        unsafe {
            service_and_folder().expect("the task library can be read");
        }
    }

    #[test]
    #[ignore = "registers a logon task on the computer, so it is run by hand"]
    fn the_logon_task_can_be_made_and_taken_away_again() {
        // Registering a task in the task library needs administrator
        // rights, the same as it did when the task was made with the
        // command line tool. This is run from a copy that has them.
        // If there is already a task with that name it belongs to a real
        // installation, so it is left alone.
        if exists() {
            println!("a task with that name is already there; leaving it alone");
            return;
        }
        assert!(!exists(), "the task should not be there to begin with");

        let exe = std::env::current_exe().expect("this program can find itself");
        let path = exe.to_string_lossy().to_string();
        install(&path).expect("the logon task can be registered");
        assert!(exists(), "the task should be there afterwards");

        remove().expect("the logon task can be removed");
        assert!(!exists(), "the task should be gone afterwards");
    }
}
