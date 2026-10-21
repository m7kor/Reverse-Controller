//! The logon task, through the interface Windows documents.
//!
//! A task that starts a program when somebody signs in is made through the
//! Task Scheduler's own interface, which is what the installers of finished
//! programs use. Nothing is run from a command line, so the path of the
//! program cannot be read as anything other than a path.

use windows::core::{BSTR, Interface, VARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::TaskScheduler::{
    IAction, IExecAction, ITaskDefinition, ITaskFolder, ITaskService, TaskScheduler,
    TASK_ACTION_EXEC, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN, TASK_RUNLEVEL_HIGHEST,
    TASK_TRIGGER_LOGON,
};

/// The name of the task that starts this program at sign-in.
pub const AUTOSTART_TASK: &str = "ControllerCompanionRust";

/// The error Windows gives when there is no task with that name.
const NOT_FOUND: i32 = 0x8007_0002u32 as i32;

/// The interface between the program and Windows' own libraries.
///
/// Windows wants the calling thread to be in a place where it can talk to
/// its own pieces. This puts the thread there and puts it back the way it
/// was afterwards.
struct Apartment {
    /// Whether this is the one that made the change, and so has to undo it.
    ours: bool,
}

impl Apartment {
    fn start() -> Result<Apartment, String> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result.is_ok() {
            // Either it was not there before, or it was already there in
            // the same way. Either way this call is the one that counts and
            // it has to be undone.
            return Ok(Apartment { ours: true });
        }
        // The thread was already set up a different way. That is fine; the
        // task scheduler works in either, but this call did not make the
        // change and so must not undo it.
        if result.0 == 0x8001_011Cu32 as i32 {
            return Ok(Apartment { ours: false });
        }
        Err(format!("Windows could not be talked to (error {})", result.0))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.ours {
            unsafe { CoUninitialize() };
        }
    }
}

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

/// Is there a logon task with this name?
pub fn exists() -> bool {
    let Ok(_apartment) = Apartment::start() else {
        return false;
    };
    unsafe {
        let Ok((_service, folder)) = service_and_folder() else {
            return false;
        };
        folder.GetTask(&BSTR::from(AUTOSTART_TASK)).is_ok()
    }
}

/// Remove the logon task, if there is one.
///
/// Removing a task needs administrator rights, and a task that is not there
/// is not a problem, so both are reported as success.
pub fn remove() -> Result<(), String> {
    let _apartment = Apartment::start()?;
    unsafe {
        let (_service, folder) = service_and_folder()?;
        match folder.DeleteTask(&BSTR::from(AUTOSTART_TASK), 0) {
            Ok(()) => Ok(()),
            Err(error) if error.code().0 == NOT_FOUND => Ok(()),
            Err(error) => Err(format!("the logon task could not be removed ({error})")),
        }
    }
}

/// Register the logon task that starts this program at sign-in.
///
/// The task runs with the highest rights the signed-in user has, and runs
/// for whichever user signs in. The program to run is given as a path, not
/// as a command line.
pub fn install(exe_path: &str) -> Result<(), String> {
    let _apartment = Apartment::start()?;
    unsafe {
        let (service, folder) = service_and_folder()?;
        let definition: ITaskDefinition = service
            .NewTask(0)
            .map_err(|error| format!("the task could not be made ({error})"))?;

        // Run with the highest rights the user has, so the program starts
        // the same way whether it is signed in as an administrator or not.
        definition
            .Principal()
            .map_err(|error| format!("the task's owner could not be read ({error})"))?
            .SetRunLevel(TASK_RUNLEVEL_HIGHEST)
            .map_err(|error| format!("the task could not be made to run with the highest rights ({error})"))?;

        // At sign-in, for whichever user signs in.
        definition
            .Triggers()
            .map_err(|error| format!("the task triggers could not be read ({error})"))?
            .Create(TASK_TRIGGER_LOGON)
            .map_err(|error| format!("the task trigger could not be made ({error})"))?;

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
                &BSTR::from(AUTOSTART_TASK),
                &definition,
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::default(),
                &VARIANT::default(),
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::default(),
            )
            .map_err(|error| format!("the logon task could not be registered ({error})"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_scheduler_can_be_reached_without_special_rights() {
        // Reading the tasks and taking away one that is not there both work
        // without any special rights, which shows the scheduler itself can
        // be talked to.
        let _ = exists();
        remove().expect("taking away a task that is not there is not a problem");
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
