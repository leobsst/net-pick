//! Côté interface : démarre le moteur avec élévation et dialogue avec lui.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};

use crate::{
    ipc::{FromEngine, Session, Status, ToEngine, line},
    model::{Config, data_dir},
};

const START_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Stopped,
    /// Le mot de passe est demandé, puis le moteur s'installe.
    Starting,
    Running,
    Failed(String),
}

struct Link {
    phase: Phase,
    status: Status,
    config: Config,
    engine: Option<TcpStream>,
}

pub struct Controller {
    link: Arc<Mutex<Link>>,
    session: PathBuf,
}

impl Controller {
    pub fn new(config: Config) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let path = data_dir()?.join("session.json");
        let session = Session::create(listener.local_addr()?.port(), &path)?;
        let link =
            Arc::new(Mutex::new(Link { phase: Phase::Stopped, status: Status::default(), config, engine: None }));
        let shared = link.clone();
        // Écoute permanente : un moteur laissé actif se reconnecte tout seul.
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (shared, session) = (shared.clone(), session.clone());
                thread::spawn(move || {
                    let _ = serve(stream, &session, &shared);
                });
            }
        });
        Ok(Self { link, session: path })
    }

    fn link(&self) -> MutexGuard<'_, Link> {
        self.link.lock().unwrap()
    }

    pub fn snapshot(&self) -> (Phase, Status) {
        let link = self.link();
        (link.phase.clone(), link.status.clone())
    }

    pub fn set_config(&self, config: &Config) {
        let mut link = self.link();
        link.config = config.clone();
        send(&mut link, &ToEngine::Config(config.clone()));
    }

    pub fn stop(&self) {
        send(&mut self.link(), &ToEngine::Shutdown);
    }

    pub fn start(&self) {
        {
            let mut link = self.link();
            if matches!(link.phase, Phase::Starting | Phase::Running) {
                return;
            }
            link.phase = Phase::Starting;
        }
        let (shared, session) = (self.link.clone(), self.session.clone());
        thread::spawn(move || {
            let failure = match launch(&session) {
                Err(e) => Some(format!("{e:#}")),
                Ok(()) => {
                    let since = Instant::now();
                    while since.elapsed() < START_TIMEOUT && shared.lock().unwrap().phase == Phase::Starting {
                        thread::sleep(Duration::from_millis(200));
                    }
                    Some("le moteur n'a pas répondu".into())
                }
            };
            let mut link = shared.lock().unwrap();
            if let (Phase::Starting, Some(message)) = (&link.phase, failure) {
                link.phase = Phase::Failed(message);
            }
        });
    }
}

fn send(link: &mut Link, message: &ToEngine) {
    if let Some(engine) = &mut link.engine {
        let _ = engine.write_all(&line(message));
    }
}

fn serve(mut stream: TcpStream, session: &Session, shared: &Mutex<Link>) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut text = String::new();
    // Un inconnu ne doit pas nous faire accumuler une ligne sans fin.
    std::io::Read::take(&mut reader, 1024).read_line(&mut text)?;
    match serde_json::from_str(&text)? {
        FromEngine::Hello { token } if token == session.engine_token => {}
        _ => bail!("moteur non reconnu"),
    }
    stream.set_read_timeout(None)?;
    stream.write_all(&line(&ToEngine::Hello { token: session.gui_token.clone() }))?;
    {
        let mut link = shared.lock().unwrap();
        stream.write_all(&line(&ToEngine::Config(link.config.clone())))?;
        link.engine = Some(stream);
    }

    let mut fatal = None;
    for text in reader.lines() {
        let Ok(text) = text else { break };
        match serde_json::from_str(&text) {
            Ok(FromEngine::Status(status)) => {
                let mut link = shared.lock().unwrap();
                link.status = status;
                link.phase = Phase::Running;
            }
            Ok(FromEngine::Fatal(message)) => fatal = Some(message),
            _ => {}
        }
    }
    let mut link = shared.lock().unwrap();
    link.engine = None;
    link.status = Status::default();
    link.phase = fatal.map_or(Phase::Stopped, Phase::Failed);
    Ok(())
}

#[cfg(target_os = "macos")]
fn launch(session: &Path) -> Result<()> {
    let shell = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"));
    let command = format!("{} engine --session {} >/dev/null 2>&1 &", shell(&std::env::current_exe()?), shell(session));
    let script = format!(
        "do shell script \"{}\" with prompt \"NetPick a besoin de vos droits d'administrateur pour diriger le trafic réseau.\" with administrator privileges",
        command.replace('\\', r"\\").replace('"', "\\\"")
    );
    let out = std::process::Command::new("/usr/bin/osascript").args(["-e", &script]).output()?;
    if out.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    // -128 : l'utilisateur a fermé la demande de mot de passe.
    if error.contains("-128") {
        bail!("autorisation refusée");
    }
    bail!("{}", error.trim())
}

#[cfg(windows)]
fn launch(session: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_HIDE};
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let exe = wide(std::env::current_exe()?.as_os_str());
    let args = wide(format!("engine --session \"{}\"", session.display()).as_ref());
    let verb = wide("runas".as_ref());
    let code = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe.as_ptr(), args.as_ptr(), std::ptr::null(), SW_HIDE)
    };
    // Au-dessus de 32, le programme a été lancé (convention de ShellExecute).
    if code as usize > 32 {
        return Ok(());
    }
    bail!("autorisation refusée")
}
