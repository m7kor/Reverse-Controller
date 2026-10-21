//! The Windows Task Scheduler, used for the elevated logon entry.
//!
//! The app starts at sign-in with the highest rights, so that a user who
//! signs in gets the program without a consent prompt. That needs a
//! Scheduled Task, and the Task Scheduler is reached through its own COM
//! interface rather than through a command-line tool.
//!
//! The task is described with the XML the scheduler itself documents, so
//! what is registered can be read back and compared.
//!
//! The method indices below are the ones in the `ITaskService` and
//! `ITaskFolder` vtables as the Windows SDK declares them. Both interfaces
//! are dispatch interfaces, so their vtables start with the seven entries
//! of `IDispatch` rather than the three of `IUnknown`.

use std::ffi::c_void;

/// A COM interface identifier.
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

/// `CLSID_TaskScheduler` — `{0F87369F-A4E5-4CFC-BD3E-73E6154572DD}`
const CLSID_TASK_SCHEDULER: Guid = Guid {
    data1: 0x0F87_369F,
    data2: 0xA4E5,
    data3: 0x4CFC,
    data4: [0xBD, 0x3E, 0x73, 0xE6, 0x15, 0x45, 0x72, 0xDD],
};

/// `IID_ITaskService` — `{2FABA4C7-4DA9-4013-9697-20CC3FD40F85}`
const IID_ITASK_SERVICE: Guid = Guid {
    data1: 0x2FAB_A4C7,
    data2: 0x4DA9,
    data3: 0x4013,
    data4: [0x96, 0x97, 0x20, 0xCC, 0x3F, 0xD4, 0x0F, 0x85],
};

/// A COM `VARIANT`, which is sixteen bytes.
#[repr(C)]
#[derive(Clone, Copy)]
struct Variant {
    vt: u16,
    reserved: [u16; 3],
    data: [u8; 8],
}

impl Variant {
    /// An empty variant, which is how an optional argument is left out.
    fn empty() -> Variant {
        Variant { vt: 0, reserved: [0; 3], data: [0; 8] }
    }
}

/// A BSTR that frees itself.
struct Bstr(*mut u16);

impl Bstr {
    fn new(text: &str) -> Bstr {
        #[link(name = "oleaut32")]
        extern "system" {
            fn SysAllocString(s: *const u16) -> *mut u16;
        }
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        Bstr(unsafe { SysAllocString(wide.as_ptr()) })
    }
}

impl Drop for Bstr {
    fn drop(&mut self) {
        #[link(name = "oleaut32")]
        extern "system" {
            fn SysFreeString(s: *mut u16);
        }
        unsafe { SysFreeString(self.0) }
    }
}

/// Open a COM apartment for the length of a call.
struct ComApartment;

impl ComApartment {
    /// Fails when the thread is already in an apartment of another kind.
    fn open() -> Result<ComApartment, String> {
        #[link(name = "ole32")]
        extern "system" {
            fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> i32;
        }
        /// COINIT_APARTMENTTHREADED
        const COINIT_APARTMENTTHREADED: u32 = 0x2;
        let result = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        if result < 0 {
            return Err(format!("could not open a COM apartment (error {result})"));
        }
        Ok(ComApartment)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        #[link(name = "ole32")]
        extern "system" {
            fn CoUninitialize();
        }
        unsafe { CoUninitialize() };
    }
}

/// The task scheduler, connected.
struct Service {
    service: *mut c_void,
}

impl Service {
    /// Connect to the task scheduler.
    fn connect() -> Result<Service, String> {
        #[link(name = "ole32")]
        extern "system" {
            fn CoCreateInstance(
                rclsid: *const Guid,
                pUnkOuter: *mut c_void,
                dwClsContext: u32,
                riid: *const Guid,
                ppv: *mut *mut c_void,
            ) -> i32;
        }
        /// CLSCTX_INPROC_SERVER
        const CLSCTX_INPROC_SERVER: u32 = 1;
        let mut service: *mut c_void = std::ptr::null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_TASK_SCHEDULER,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ITASK_SERVICE,
                &mut service,
            )
        };
        if hr < 0 || service.is_null() {
            return Err(format!("could not reach the task scheduler (error {hr})"));
        }
        // ITaskService::Connect is the eleventh method of the vtable.
        type Connect =
            unsafe extern "system" fn(*mut c_void, *mut Variant, *mut Variant, *mut Variant, *mut Variant) -> i32;
        let vtable = unsafe { *(service as *mut *mut usize) };
        let connect: Connect = unsafe { std::mem::transmute(*vtable.add(10)) };
        // Everything is left empty, which means "the account this process is
        // running as".
        let mut server = Variant::empty();
        let mut user = Variant::empty();
        let mut domain = Variant::empty();
        let mut password = Variant::empty();
        let hr = unsafe {
            connect(
                service,
                &mut server,
                &mut user,
                &mut domain,
                &mut password,
            )
        };
        if hr < 0 {
            return Err(format!("could not connect to the task scheduler (error {hr})"));
        }
        Ok(Service { service })
    }

    /// The folder a task lives in.
    fn folder(&self, path: &str) -> Result<*mut c_void, String> {
        // ITaskService::GetFolder is the eighth method of the vtable.
        type GetFolder = unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32;
        let vtable = unsafe { *(self.service as *mut *mut usize) };
        let get_folder: GetFolder = unsafe { std::mem::transmute(*vtable.add(7)) };
        let path = Bstr::new(path);
        let mut folder: *mut c_void = std::ptr::null_mut();
        let hr = unsafe { get_folder(self.service, path.0, &mut folder) };
        if hr < 0 || folder.is_null() {
            return Err(format!("could not open the task folder (error {hr})"));
        }
        Ok(folder)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            type Release = unsafe extern "system" fn(*mut c_void) -> u32;
            let vtable = *(self.service as *mut *mut usize);
            let release: Release = std::mem::transmute(*vtable.add(2));
            release(self.service);
        }
    }
}

/// Is there a task with this name in the root folder?
pub fn task_exists(name: &str) -> bool {
    let Ok(_apartment) = ComApartment::open() else {
        return false;
    };
    let Ok(service) = Service::connect() else {
        return false;
    };
    let Ok(folder) = service.folder("\\") else {
        return false;
    };
    // ITaskFolder::GetTask is the fourteenth method of the vtable.
    type GetTask = unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32;
    let vtable = unsafe { *(folder as *mut *mut usize) };
    let get_task: GetTask = unsafe { std::mem::transmute(*vtable.add(13)) };
    let task_name = Bstr::new(name);
    let mut task: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { get_task(folder, task_name.0, &mut task) };
    hr >= 0 && !task.is_null()
}

/// Remove a task. Says nothing if it was not there.
pub fn delete_task(name: &str) -> Result<(), String> {
    let _apartment = ComApartment::open()?;
    let service = Service::connect()?;
    let folder = service.folder("\\")?;
    // ITaskFolder::DeleteTask is the sixteenth method of the vtable.
    type DeleteTask = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;
    let vtable = unsafe { *(folder as *mut *mut usize) };
    let delete: DeleteTask = unsafe { std::mem::transmute(*vtable.add(15)) };
    let task_name = Bstr::new(name);
    let hr = unsafe { delete(folder, task_name.0, 0) };
    if hr < 0 {
        return Err(format!("could not remove the task (error {hr})"));
    }
    Ok(())
}

/// Register a task that runs at every sign-in, with the highest rights.
///
/// `exe` and `working_dir` are the program and the folder it runs in; `args`
/// is what is passed to it.
pub fn register_logon_task(
    name: &str,
    exe: &str,
    args: &str,
    working_dir: &str,
) -> Result<(), String> {
    let _apartment = ComApartment::open()?;
    let service = Service::connect()?;
    let folder = service.folder("\\")?;
    let xml = logon_task_xml(name, exe, args, working_dir);
    // ITaskFolder::RegisterTask is the seventeenth method of the vtable.
    type RegisterTask = unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        *const u16,
        i32,
        *mut *mut c_void,
    ) -> i32;
    let vtable = unsafe { *(folder as *mut *mut usize) };
    let register: RegisterTask = unsafe { std::mem::transmute(*vtable.add(16)) };
    /// TASK_LOGON_INTERACTIVE_TOKEN
    const TASK_LOGON_INTERACTIVE_TOKEN: i32 = 3;
    let path = Bstr::new(&format!("\\{name}"));
    let body = Bstr::new(&xml);
    let mut task: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        register(
            folder,
            path.0,
            body.0,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &mut task,
        )
    };
    if hr < 0 {
        return Err(format!("could not register the task (error {hr})"));
    }
    Ok(())
}

/// Escape a value for the task XML.
fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// The XML that describes the logon task.
///
/// This is the format the Task Scheduler itself documents. The task runs for
/// the account that registers it, at their sign-in, with the highest rights
/// the account has.
fn logon_task_xml(name: &str, exe: &str, args: &str, working_dir: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>Reverse Controller</Author>
    <Description>Start Reverse Controller when the user signs in.</Description>
    <URI>\{uri}</URI>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{account}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
      <WorkingDirectory>{directory}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#,
        uri = xml_escape(name),
        account = xml_escape(&current_account()),
        command = xml_escape(exe),
        arguments = xml_escape(args),
        directory = xml_escape(working_dir),
    )
}

/// The name of the account the program is running as.
fn current_account() -> String {
    #[link(name = "advapi32")]
    extern "system" {
        fn GetUserNameW(lpBuffer: *mut u16, pcbBuffer: *mut u32) -> i32;
    }
    let mut size: u32 = 0;
    unsafe {
        // Ask for the size first, then the name.
        GetUserNameW(std::ptr::null_mut(), &mut size);
    }
    let mut buffer = vec![0u16; (size as usize).max(1)];
    let mut length = buffer.len() as u32;
    let ok = unsafe { GetUserNameW(buffer.as_mut_ptr(), &mut length) };
    if ok == 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_xml_carries_the_program_and_the_account() {
        let xml = logon_task_xml(
            "ControllerCompanionRust",
            r"C:\Program Files\Reverse Controller\ReverseController.exe",
            "--autostart",
            r"C:\Program Files\Reverse Controller",
        );
        assert!(xml.contains(r"<Command>C:\Program Files\Reverse Controller\ReverseController.exe</Command>"));
        assert!(xml.contains("<Arguments>--autostart</Arguments>"));
        assert!(xml.contains(r"<WorkingDirectory>C:\Program Files\Reverse Controller</WorkingDirectory>"));
        // The task must run with the highest rights the account has, and at
        // every sign-in.
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<LogonTrigger>"));
        // And it must run as somebody.
        assert!(!current_account().is_empty());
    }

    #[test]
    fn the_task_xml_escapes_what_it_quotes() {
        // A path with an ampersand in it would otherwise end the element
        // early and the task would not parse.
        let xml = logon_task_xml("Test", r"C:\A&B\app.exe", "--x", r"C:\A&B");
        assert!(xml.contains(r"<Command>C:\A&amp;B\app.exe</Command>"));
        assert!(xml.contains(r"<WorkingDirectory>C:\A&amp;B</WorkingDirectory>"));
        assert!(!xml.contains(r"C:\A&B"));
    }

    #[test]
    fn registering_a_task_reports_a_clean_error() {
        // Registering needs the rights to write to the task store, which a
        // test may not have. What matters here is that the call reports a
        // plain failure rather than crashing.
        match register_logon_task(
            "ControllerCompanionRustTestTask",
            r"C:\Program Files\Reverse Controller\ReverseController.exe",
            "--autostart",
            r"C:\Program Files\Reverse Controller",
        ) {
            Ok(()) => {
                let _ = delete_task("ControllerCompanionRustTestTask");
            }
            Err(message) => {
                println!("registration refused: {message}");
            }
        }
    }

    #[test]
    fn the_task_scheduler_can_be_reached() {
        // This is the check that the interface indices are right: a wrong
        // index would not return a task scheduler at all.
        let _apartment = ComApartment::open().expect("a COM apartment");
        let service = Service::connect().expect("the task scheduler");
        let folder = service.folder("\\").expect("the root folder");
        assert!(!folder.is_null());
        // A task that was never registered is simply not there.
        assert!(!task_exists("ControllerCompanionRustThatDoesNotExist"));
    }

    #[test]
    fn a_task_windows_shipped_can_be_found() {
        // Reading a task that is really there proves the whole path: the
        // service, the folder and the task itself.
        let found = [
            "\\Microsoft\\Windows\\Defrag\\ScheduledDefrag",
            "\\Microsoft\\Windows\\DiskDiagnostic\\Microsoft-Windows-DiskDiagnosticDataCollector",
            "\\Microsoft\\Windows\\Maintenance\\Scheduled Start",
        ]
        .iter()
        .any(|path| task_exists(path));
        assert!(found, "a task Windows ships should be found");
    }

    #[test]
    fn the_task_description_is_well_formed() {
        // The scheduler reads this as XML, so it has to balance.
        let xml = logon_task_xml(
            "ControllerCompanionRust",
            r"C:\Program Files\Reverse Controller\ReverseController.exe",
            "--autostart",
            r"C:\Program Files\Reverse Controller",
        );
        let mut depth: i32 = 0;
        let mut tag = String::new();
        for c in xml.chars() {
            match c {
                '<' => {
                    tag.clear();
                }
                '>' => {
                    let name = tag.trim();
                    if name.starts_with('/') {
                        depth -= 1;
                        assert!(depth >= 0, "a closing tag without an opening one: {name}");
                    } else if !name.starts_with('?') && !name.starts_with("![") && !name.is_empty() {
                        depth += 1;
                    }
                }
                _ => tag.push(c),
            }
        }
        assert_eq!(depth, 0, "the task description is not balanced");
    }
}
