//! Runs a streamer. It never outlives the agent, and the agent never ends a
//! program that is not its own: somebody may run a Sunshine besides.

use std::{fs, io, path::{Path, PathBuf}, process::Stdio, time::{Duration, Instant}};

use tokio::{io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader}, process::{Child, Command}, sync::{mpsc, watch}, time::timeout};

/// How long a streamer has to end by itself.
const FAREWELL: Duration = Duration::from_secs(3);
const LOG_LIMIT: u64 = 20 << 20;
/// Written for every frame.
const NOISE: [&str; 5] = ["[gamestream-server] va", "[gamestream-server] vpp_out_surface:", "[gamestream-server] encode_surface returned", "[gamestream-server] Encoded frame size:", "[gamestream-server] VPP va"];

#[derive(Debug, Default)]
pub struct Plan {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(&'static str, String)>,
    pub folder: PathBuf,
    pub log: PathBuf,
    /// Remembers what runs, for a system that would leave it running if the
    /// agent were killed.
    pub note: PathBuf,
}

pub struct Process {
    pub started: Instant,
    ended: watch::Receiver<bool>,
    stop: mpsc::Sender<()>,
}

/// A command without a window of its own that ends with the agent.
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    #[cfg(target_os = "linux")]
    // SAFETY: prctl may be called between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    command
}

impl Process {
    pub async fn start(plan: &Plan) -> io::Result<Self> {
        end_forgotten(plan).await;
        let mut child = command(&plan.program).args(&plan.args).envs(plan.env.iter().map(|(k, v)| (k, v))).current_dir(&plan.folder).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        #[cfg(windows)]
        job::add(&child);
        let pid = child.id().unwrap_or_default();
        if cfg!(unix) {
            let _ = fs::write(&plan.note, format!("{pid}\n{}", plan.program.display()));
        }
        let log = log(&plan.log).await;
        if let Some(out) = child.stdout.take() {
            tokio::spawn(copy(out, log.clone()));
        }
        if let Some(out) = child.stderr.take() {
            tokio::spawn(copy(out, log));
        }
        let (stop, stopped) = mpsc::channel(1);
        let (end, ended) = watch::channel(false);
        tokio::spawn(async move {
            look_after(child, stopped).await;
            end.send_replace(true);
        });
        tracing::info!(target: "streamer", program = %plan.program.display(), pid, "started");
        Ok(Self { started: Instant::now(), ended, stop })
    }

    pub fn running(&self) -> bool {
        !*self.ended.borrow()
    }

    pub fn ended(&self) -> impl Future<Output = ()> + use<> {
        let mut ended = self.ended.clone();
        async move { drop(ended.wait_for(|e| *e).await) }
    }

    pub async fn stop(self) {
        let _ = self.stop.send(()).await;
        self.ended().await;
    }
}

/// Until it ended, by itself or because it was told to or the agent dropped it.
async fn look_after(mut child: Child, mut stopped: mpsc::Receiver<()>) {
    tokio::select! {
        status = child.wait() => return match status {
            Ok(status) => tracing::warn!(target: "streamer", %status, "ended by itself"),
            Err(error) => tracing::warn!(target: "streamer", %error, "lost"),
        },
        _ = stopped.recv() => {}
    }
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: the child was not waited for yet, so the number is its own.
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        if timeout(FAREWELL, child.wait()).await.is_ok() {
            return;
        }
    }
    if timeout(FAREWELL, child.kill()).await.is_err() {
        tracing::warn!(target: "streamer", "does not end");
    }
}

async fn log(path: &Path) -> mpsc::Sender<Vec<u8>> {
    let (lines, mut incoming) = mpsc::channel::<Vec<u8>>(256);
    let _ = fs::create_dir_all(path.parent().unwrap_or(Path::new("")));
    let long = fs::metadata(path).is_ok_and(|m| m.len() > LOG_LIMIT);
    let file = tokio::fs::OpenOptions::new().create(true).write(true).append(!long).truncate(long).open(path).await;
    tokio::spawn(async move {
        let mut file = file.inspect_err(|error| tracing::warn!(target: "streamer", %error, "no log")).ok();
        // Read in any case, or the streamer would wait for the pipe forever.
        while let Some(line) = incoming.recv().await {
            if let Some(file) = &mut file {
                let _ = file.write_all(&line).await;
                if incoming.is_empty() {
                    let _ = file.flush().await;
                }
            }
        }
    });
    lines
}

async fn copy(from: impl AsyncRead + Unpin, to: mpsc::Sender<Vec<u8>>) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line).await.is_ok_and(|n| n > 0) {
        if !NOISE.iter().any(|n| line.starts_with(n.as_bytes())) {
            let _ = to.send(std::mem::take(&mut line)).await;
        }
        line.clear();
    }
}

/// Ends a streamer an agent that was killed left behind, if it is ours beyond
/// doubt.
async fn end_forgotten(plan: &Plan) {
    #[cfg(unix)]
    if let Ok(note) = fs::read_to_string(&plan.note)
        && let Some((pid, program)) = note.split_once('\n')
        && let Ok(pid) = pid.parse::<i32>()
        && pid > 1
        && program_of(pid).is_some_and(|p| p == Path::new(program))
    {
        tracing::info!(target: "streamer", pid, "ending one that an earlier agent left");
        // SAFETY: no memory is involved.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let _ = fs::remove_file(&plan.note);
}

#[cfg(target_os = "linux")]
fn program_of(pid: i32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(target_os = "macos")]
fn program_of(pid: i32) -> Option<PathBuf> {
    let out = std::process::Command::new("ps").args(["-o", "comm=", "-p", &pid.to_string()]).output().ok()?;
    Some(String::from_utf8(out.stdout).ok()?.trim().into())
}

#[cfg(windows)]
mod job {
    use std::{mem, ptr, sync::OnceLock};

    use tokio::process::Child;
    use windows_sys::Win32::{Foundation::HANDLE, System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject}};

    /// Windows ends everything in it as soon as the agent is gone. Never closed.
    fn job() -> HANDLE {
        static JOB: OnceLock<usize> = OnceLock::new();
        *JOB.get_or_init(|| {
            // SAFETY: plain numbers; zero is a valid value of each.
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the limits are whole and of the size told.
            unsafe {
                let job = CreateJobObjectW(ptr::null(), ptr::null());
                SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32);
                job as usize
            }
        }) as HANDLE
    }

    pub fn add(child: &Child) {
        if let Some(handle) = child.raw_handle() {
            // SAFETY: the child holds its handle open.
            unsafe { AssignProcessToJobObject(job(), handle.cast()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(folder: &Path, script: &str) -> Plan {
        let (program, args) = if cfg!(windows) { ("cmd.exe", vec!["/d", "/c", script]) } else { ("/bin/sh", vec!["-c", script]) };
        Plan { program: program.into(), args: args.into_iter().map(str::to_owned).collect(), folder: folder.into(), log: folder.join("logs/out.log"), note: folder.join("pid"), env: vec![("ANSWER", "42".into())] }
    }

    #[tokio::test]
    async fn writes_down_what_matters() {
        let folder = tempfile::tempdir().unwrap();
        let answer = if cfg!(windows) { "%ANSWER%" } else { "$ANSWER" };
        let process = Process::start(&plan(folder.path(), &format!("echo answer {answer}&& echo [gamestream-server] vaSync&& echo last"))).await.unwrap();
        process.ended().await;
        assert!(!process.running());
        for _ in 0..100 {
            let text = fs::read_to_string(folder.path().join("logs/out.log")).unwrap_or_default();
            if text.contains("last") {
                assert!(text.contains("answer 42") && !text.contains("vaSync"));
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("nothing was written");
    }

    #[tokio::test]
    async fn stops_when_told_to() {
        let folder = tempfile::tempdir().unwrap();
        let process = Process::start(&plan(folder.path(), if cfg!(windows) { "ping -n 60 127.0.0.1" } else { "sleep 60" })).await.unwrap();
        assert!(process.running());
        timeout(Duration::from_secs(10), process.stop()).await.unwrap();
    }
}
