//! Du processus à l'application que l'utilisateur reconnaît.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::AppId;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct App {
    pub id: AppId,
    pub name: String,
    /// Exécutable exact : une règle peut le viser plutôt que l'application.
    pub exe: String,
}

impl App {
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        [self.exe.as_str(), self.id.as_str()].into_iter()
    }
}

/// Application correspondant à un chemin (bundle `.app` ou exécutable).
pub fn from_path(path: &Path) -> App {
    let exe = normalize(path);
    // Le bundle le plus externe : « Google Chrome Helper.app » est dans Chrome.
    let bundle =
        path.ancestors().filter(|p| cfg!(target_os = "macos") && p.extension().is_some_and(|e| e == "app")).last();
    let root = bundle.unwrap_or(path);
    let name = root.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| exe.clone());
    App { id: normalize(root), name, exe }
}

fn normalize(path: &Path) -> String {
    let text = path.to_string_lossy();
    // Les chemins Windows ne distinguent pas la casse.
    if cfg!(windows) { text.to_lowercase() } else { text.into_owned() }
}

pub fn from_pid(pid: u32) -> Option<App> {
    let path = pid_path(pid)?;
    let app = from_path(&path);
    #[cfg(target_os = "macos")]
    if !app.id.ends_with(".app") {
        // Safari, par exemple, délègue son réseau à un service WebKit partagé :
        // macOS sait pour quelle application ce service travaille.
        let owner = responsible_pid(pid).filter(|p| *p != pid).and_then(pid_path).map(|p| from_path(&p));
        if let Some(owner) = owner.filter(|o| o.id.ends_with(".app")) {
            return Some(App { exe: app.exe, ..owner });
        }
    }
    Some(app)
}

#[cfg(target_os = "macos")]
fn pid_path(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..n as usize])))
}

#[cfg(target_os = "macos")]
fn responsible_pid(pid: u32) -> Option<u32> {
    use std::sync::OnceLock;
    type Lookup = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
    // Fonction non documentée : recherchée dynamiquement, ignorée si absente.
    static LOOKUP: OnceLock<Option<Lookup>> = OnceLock::new();
    let lookup = (*LOOKUP.get_or_init(|| unsafe {
        let sym = libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_get_pid_responsible_for_pid".as_ptr());
        (!sym.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, Lookup>(sym))
    }))?;
    u32::try_from(unsafe { lookup(pid as i32) }).ok().filter(|p| *p > 0)
}

#[cfg(windows)]
fn pid_path(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
    if pid == 0 || pid == 4 {
        return Some(PathBuf::from("System"));
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
    }
}

/// Applications installées. Sur Windows, la liste vient des programmes actifs
/// et de ceux ajoutés à la main.
pub fn installed() -> Vec<App> {
    let mut apps = Vec::new();
    if cfg!(target_os = "macos") {
        let mut roots = vec![PathBuf::from("/Applications"), PathBuf::from("/System/Applications")];
        roots.extend(dirs::home_dir().map(|h| h.join("Applications")));
        for root in roots {
            collect(&root, 1, &mut apps);
        }
    }
    apps
}

fn collect(dir: &Path, depth: u8, apps: &mut Vec<App>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_some_and(|e| e == "app") {
            apps.push(from_path(&path));
        } else if depth > 0 && path.is_dir() {
            collect(&path, depth - 1, apps);
        }
    }
}
