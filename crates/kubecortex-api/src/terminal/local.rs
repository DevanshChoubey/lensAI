//! The local terminal: the user's own shell on a pseudo-terminal, confined to the context the tab
//! was opened for (rules A1, A2, D1, D4, D5, D7).
//!
//! The shell runs in a private session directory made by
//! [`kubecortex_streams::terminal_scope::Scope`]: a kubeconfig holding only that context with its
//! cluster and user, and guards for `kubectl` and `helm` placed first on `PATH` that refuse
//! another cluster. For bash and zsh the directory also holds init that runs after the user's rc
//! files. On Windows the shell is PowerShell and the guards are functions in its start script.
//! The directory is owner-only and is removed when the shell has exited, on close or on drop; the
//! shell is reaped before it goes, so it never sees `KUBECONFIG` point at a missing file.

use super::{TermInput, TermIo};
use crate::backend::BoxFuture;
use kubecortex_core::{ContextId, QueryError, QueryErrorKind, Target, TermSize};
use kubecortex_streams::terminal_scope::{Scope, banner, powershell_args};
use portable_pty::{Child, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// How much output the reader thread hands over at once.
const READ_CHUNK: usize = 8 * 1024;
/// Output chunks queued between the reader thread and the session before the reader waits (the
/// shell then waits on its own output: backpressure all the way to the program).
const OUTPUT_QUEUE: usize = 64;
/// Input pieces queued for the writer thread.
const INPUT_QUEUE: usize = 16;
/// The most time output already read is still collected after the shell has exited, in total.
/// A background process that kept the terminal open must not keep the tab open.
const DRAIN_AFTER_EXIT: Duration = Duration::from_millis(300);
/// How long the exit status is waited for after the terminal closed.
const STATUS_WAIT: Duration = Duration::from_secs(2);
/// How often a full input queue is looked at again.
const INPUT_RETRY: Duration = Duration::from_millis(20);
/// How often the wait thread looks for an exit or a close request.
const WAIT_POLL: Duration = Duration::from_millis(25);

/// Where and how local terminals run. Everything is optional: left out, it comes from the
/// process environment (`$SHELL`, `$KUBECONFIG`, `$HOME`, `$XDG_RUNTIME_DIR`). Tests and
/// embedders set the fields to stay independent of the machine (rule E4).
#[derive(Debug, Clone, Default)]
pub struct LocalTerminalConfig {
    /// The program to run, instead of `$SHELL`.
    pub shell: Option<OsString>,
    /// Its arguments. Empty for an interactive shell.
    pub shell_args: Vec<OsString>,
    /// The directory the generated kubeconfig goes in, instead of `$XDG_RUNTIME_DIR` (or the
    /// system temporary directory when that is not set).
    pub runtime_dir: Option<PathBuf>,
    /// The user's kubeconfig files, in order, instead of those `$KUBECONFIG` (or
    /// `~/.kube/config`) names.
    pub user_kubeconfigs: Option<Vec<PathBuf>>,
    /// The shell's starting directory, instead of the home directory.
    pub working_dir: Option<PathBuf>,
    /// The environment the terminal is resolved against, instead of the process's. Tests set it
    /// so the shell's `HOME`, `PATH` and rc files do not depend on the machine (rule E4).
    pub environment: Option<LocalEnv>,
}

impl LocalTerminalConfig {
    /// The environment this configuration resolves against: [`LocalTerminalConfig::environment`]
    /// when set, else the process's.
    pub(crate) fn environment_or_process(&self) -> LocalEnv {
        self.environment
            .clone()
            .unwrap_or_else(LocalEnv::from_process)
    }
}

/// The parts of the process environment a local terminal reads, passed in so resolving them is
/// a pure function (rule E4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalEnv {
    /// `$SHELL`.
    pub shell: Option<OsString>,
    /// `$KUBECONFIG`.
    pub kubeconfig: Option<OsString>,
    /// The home directory.
    pub home: Option<PathBuf>,
    /// `$XDG_RUNTIME_DIR`.
    pub xdg_runtime_dir: Option<PathBuf>,
    /// The system temporary directory.
    pub temp_dir: PathBuf,
    /// `$PATH`. The shell starts with it; left out, the shell keeps the process's.
    pub path: Option<OsString>,
    /// `$ZDOTDIR`, where zsh reads its files from. Kept so the terminal's own zsh init can read
    /// the same files.
    pub zdotdir: Option<OsString>,
}

impl LocalEnv {
    /// Reads the process environment.
    pub fn from_process() -> Self {
        Self {
            shell: std::env::var_os("SHELL"),
            kubeconfig: std::env::var_os("KUBECONFIG"),
            home: std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from),
            xdg_runtime_dir: std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
            temp_dir: std::env::temp_dir(),
            path: std::env::var_os("PATH"),
            zdotdir: std::env::var_os("ZDOTDIR"),
        }
    }
}

/// What one local terminal will run, resolved from the configuration and the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalPlan {
    pub(crate) context: ContextId,
    pub(crate) program: OsString,
    pub(crate) args: Vec<OsString>,
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) runtime_dir: PathBuf,
    pub(crate) user_kubeconfigs: Vec<PathBuf>,
    /// The environment the plan was resolved against: `HOME` and `PATH` for the shell.
    pub(crate) env: LocalEnv,
    /// What runs: the user's shell, or their AI CLI (which gets no greeting of ours, and is
    /// "the tool" in the words for how it ended).
    pub(crate) program_is: Program,
}

/// What a local plan runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Program {
    /// The user's shell: greeted with the bound context.
    Shell,
    /// The user's AI CLI (decision P7): the app draws its own lines above it.
    AiTool,
}

impl Program {
    fn noun(self) -> &'static str {
        match self {
            Self::Shell => "the shell",
            Self::AiTool => "the tool",
        }
    }
}

impl LocalPlan {
    /// Resolves the configuration against the environment.
    pub(crate) fn resolve(
        config: &LocalTerminalConfig,
        env: &LocalEnv,
        context: ContextId,
    ) -> Self {
        // On Windows `$SHELL` names a POSIX shell on the machines that set it, so it is not used.
        let program = config
            .shell
            .clone()
            .or_else(|| {
                if cfg!(windows) {
                    None
                } else {
                    env.shell.clone().filter(|s| !s.is_empty())
                }
            })
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    powershell_program(env.path.as_deref())
                } else {
                    OsString::from("/bin/sh")
                }
            });
        let user_kubeconfigs = config.user_kubeconfigs.clone().unwrap_or_else(|| {
            crate::kubeconfig_paths(env.kubeconfig.as_deref(), env.home.as_deref())
        });
        let runtime_dir = config
            .runtime_dir
            .clone()
            .or_else(|| {
                env.xdg_runtime_dir
                    .clone()
                    .filter(|d| !d.as_os_str().is_empty())
            })
            .unwrap_or_else(|| env.temp_dir.clone());
        Self {
            context,
            program,
            args: config.shell_args.clone(),
            cwd: config.working_dir.clone().or_else(|| env.home.clone()),
            runtime_dir,
            user_kubeconfigs,
            env: env.clone(),
            program_is: Program::Shell,
        }
    }
}

/// The PowerShell a local terminal runs on Windows: `pwsh.exe` when it is on `PATH` (PowerShell
/// 7), else the `powershell.exe` every Windows install has.
fn powershell_program(path: Option<&OsStr>) -> OsString {
    let on_path =
        path.is_some_and(|p| std::env::split_paths(p).any(|dir| dir.join("pwsh.exe").is_file()));
    OsString::from(if on_path {
        "pwsh.exe"
    } else {
        "powershell.exe"
    })
}

/// Whether `program` is PowerShell, by its file name.
pub(crate) fn is_powershell(program: &OsStr) -> bool {
    Path::new(program).file_stem().is_some_and(|stem| {
        let stem = stem.to_string_lossy().to_ascii_lowercase();
        stem == "pwsh" || stem == "powershell"
    })
}

/// Session ids for the directories of local terminals, unique in this process.
static NEXT_SCOPE: AtomicU64 = AtomicU64::new(1);

/// Dropping this asks the wait thread to end the shell (rule D4): the session's future owns it,
/// so closing or dropping the session ends the shell.
struct CloseOnDrop {
    _close: std_mpsc::Sender<()>,
}

/// A started shell and the channels to it.
struct Running {
    guard: CloseOnDrop,
    master: Box<dyn MasterPty + Send>,
    output: mpsc::Receiver<Vec<u8>>,
    input: mpsc::Sender<Vec<u8>>,
    exit: oneshot::Receiver<Result<ExitStatus, String>>,
}

pub(crate) fn failure(context: &ContextId, message: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target: Target {
            context: context.clone(),
            namespace: None,
            kind: "Terminal".to_owned(),
            name: None,
        },
        message,
    }
}

fn pty_size(size: TermSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn spawn_thread(name: &str, body: Box<dyn FnOnce() + Send>) -> Result<(), String> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(body)
        .map(|_detached| ())
        .map_err(|e| format!("could not start a terminal thread: {e}"))
}

/// Moves the shell's output to the session until the terminal closes.
fn read_loop(reader: &mut (dyn Read + Send), out: &mpsc::Sender<Vec<u8>>) {
    let mut buf = vec![0_u8; READ_CHUNK];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let Some(piece) = buf.get(..n) else {
                    break;
                };
                if out.blocking_send(piece.to_vec()).is_err() {
                    break;
                }
            }
        }
    }
}

/// The kubeconfig files that exist. As kubectl does, a listed kubeconfig that is missing is
/// skipped rather than failing the terminal.
fn present(files: &[PathBuf]) -> Vec<PathBuf> {
    files.iter().filter(|p| p.is_file()).cloned().collect()
}

/// A shell's arguments and the extra environment its init needs.
type ShellInit = (Vec<OsString>, Vec<(String, String)>);

/// The arguments and the extra environment that make the plan's shell read the session's init:
/// PowerShell's start script on Windows, the shell's own init files (bash `--rcfile`, zsh
/// `ZDOTDIR`) elsewhere. The init arguments come first, so a shell's long options are read
/// before the plan's own arguments (bash ignores `--rcfile` after a short option such as `-l`).
fn shell_invocation(plan: &LocalPlan, scope: &Scope) -> Result<ShellInit, String> {
    if cfg!(windows) {
        let start = scope
            .powershell_start(None)
            .map_err(|e| format!("could not write the terminal's start script: {e}"))?;
        return Ok((
            powershell_args(&start)
                .into_iter()
                .map(OsString::from)
                .collect(),
            Vec::new(),
        ));
    }
    let zdotdir = plan
        .env
        .zdotdir
        .as_ref()
        .map(|z| z.to_string_lossy().into_owned());
    let init = scope.shell_start_with(&plan.program.to_string_lossy(), zdotdir.as_deref());
    let args = init
        .args
        .into_iter()
        .map(OsString::from)
        .chain(plan.args.iter().cloned())
        .collect();
    Ok((args, init.env))
}

/// The command for the shell: its program and arguments, the working directory, and the
/// environment. `KUBECONFIG` is the session's one file, `PATH` has the guards first, and the
/// `KUBECORTEX_CONTEXT` (and `LENSAI_CONTEXT`, its name before the rename) names the tab's context
/// for the prompt.
fn shell_command(
    plan: &LocalPlan,
    scope: &Scope,
    args: &[OsString],
    shell_env: &[(String, String)],
) -> CommandBuilder {
    let mut command = CommandBuilder::new(&plan.program);
    command.args(args);
    if let Some(cwd) = &plan.cwd {
        command.cwd(cwd);
    }
    command.env("KUBECONFIG", &scope.kubeconfig);
    if let Some(home) = &plan.env.home {
        command.env("HOME", home);
    }
    // The guards go first on PATH. Where there are none (Windows), the PATH is the plan's.
    let path = plan.env.path.clone().or_else(|| std::env::var_os("PATH"));
    if let Some(guarded) = scope.path_with_guards(path.clone()).or(path) {
        command.env("PATH", guarded);
    }
    for (key, value) in shell_env {
        command.env(key, value);
    }
    command.env("TERM", "xterm-256color");
    command.env("KUBECORTEX_CONTEXT", &plan.context.0);
    // The name before the rename too, so a prompt the user set up under lensAI keeps working.
    command.env("LENSAI_CONTEXT", &plan.context.0);
    command
}

/// Creates the session directory, the pseudo-terminal and the shell, and the threads that move
/// bytes. Blocks, so it runs on the blocking pool (rule D1). Nothing is left behind on failure:
/// the directory is removed when the scope is dropped.
fn start(plan: &LocalPlan, size: TermSize) -> Result<Running, String> {
    let existing = present(&plan.user_kubeconfigs);
    // When the runtime directory itself is the problem, the message names it and says how to fix
    // it; any other failure (a kubeconfig without the context, say) is shown as it came.
    let directory_missing = !plan.runtime_dir.is_dir();
    let scope = Scope::create_in(
        &plan.runtime_dir,
        NEXT_SCOPE.fetch_add(1, Ordering::SeqCst),
        &plan.context.0,
        None,
        &existing,
        false,
    )
    .map_err(|e| {
        if directory_missing {
            format!(
                "could not set up the terminal for {} in {}: {e}. Set XDG_RUNTIME_DIR to a \
                 directory you can write to.",
                plan.context.0,
                plan.runtime_dir.display()
            )
        } else {
            format!("could not set up the terminal for {}: {e}", plan.context.0)
        }
    })?;
    let (args, shell_env) = shell_invocation(plan, &scope)?;
    let program = plan.program.to_string_lossy().into_owned();
    let pair = native_pty_system()
        .openpty(pty_size(size))
        .map_err(|e| format!("could not open a pseudo-terminal: {e}"))?;
    let command = shell_command(plan, &scope, &args, &shell_env);
    let mut child = pair.slave.spawn_command(command).map_err(|e| {
        format!(
            "could not start {program}: {e}. Check that $SHELL points to a program you can run."
        )
    })?;
    // The shell holds the slave side now; ours must close so the master sees the shell leave.
    drop(pair.slave);
    let mut killer = child.clone_killer();
    let master = pair.master;
    let mut reader = master
        .try_clone_reader()
        .map_err(|e| format!("could not read from the terminal: {e}"))?;
    let mut writer = master
        .take_writer()
        .map_err(|e| format!("could not write to the terminal: {e}"))?;

    let (out_tx, output) = mpsc::channel::<Vec<u8>>(OUTPUT_QUEUE);
    let (input, mut in_rx) = mpsc::channel::<Vec<u8>>(INPUT_QUEUE);
    let (exit_tx, exit) = oneshot::channel();
    let (close, close_rx) = std_mpsc::channel::<()>();
    spawn_thread(
        "lens-pty-read",
        Box::new(move || read_loop(reader.as_mut(), &out_tx)),
    )?;
    spawn_thread(
        "lens-pty-write",
        Box::new(move || {
            while let Some(bytes) = in_rx.blocking_recv() {
                if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                    break;
                }
            }
        }),
    )?;
    // The wait thread owns the child and the session directory: the directory is removed only
    // once the shell has been reaped, so a surviving shell never finds `KUBECONFIG` pointing at a
    // missing file.
    let waiter = spawn_thread(
        "lens-pty-wait",
        Box::new(move || {
            let status = wait_for_exit(child.as_mut(), &close_rx);
            drop(scope);
            // The receiver is gone when the session was closed; nobody needs the status then.
            let _unneeded = exit_tx.send(status);
        }),
    );
    if let Err(message) = waiter {
        // The child could not be handed to a wait thread; end it here.
        let _best_effort = killer.kill();
        return Err(message);
    }
    Ok(Running {
        guard: CloseOnDrop { _close: close },
        master,
        output,
        input,
        exit,
    })
}

/// Waits for the shell to exit. When the close side is dropped first, ends the shell: SIGHUP,
/// as a terminal emulator closing its window does, then SIGKILL after a short grace period if
/// it ignores that (`portable_pty`'s `Child::kill` does both).
fn wait_for_exit(
    child: &mut (dyn Child + Send + Sync),
    close: &std_mpsc::Receiver<()>,
) -> Result<ExitStatus, String> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => return Err(error.to_string()),
        }
        match close.recv_timeout(WAIT_POLL) {
            Err(std_mpsc::RecvTimeoutError::Timeout) => {}
            Ok(()) | Err(std_mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(error) = child.kill() {
                    tracing::debug!(%error, "ending the shell: it may have exited already");
                }
                return child.wait().map_err(|e| e.to_string());
            }
        }
    }
}

/// The words for how the program (`noun`, "the shell") ended.
fn exit_reason(status: &Result<ExitStatus, String>, noun: &str) -> String {
    match status {
        Ok(status) => match status.signal() {
            Some(signal) => format!("{noun} was ended by signal {signal}"),
            None => format!("{noun} exited with code {}", status.exit_code()),
        },
        Err(error) => format!("{noun}'s exit status could not be read: {error}"),
    }
}

/// Runs a local terminal until the shell exits or the future is dropped.
pub(crate) fn run_local(
    plan: LocalPlan,
    size: TermSize,
    io: TermIo,
) -> BoxFuture<Result<(), QueryError>> {
    Box::pin(async move {
        let context = plan.context.clone();
        let program_is = plan.program_is;
        let greeting = match program_is {
            Program::Shell => banner(&plan.context.0, None, false),
            Program::AiTool => String::new(),
        };
        let started = tokio::task::spawn_blocking(move || start(&plan, size))
            .await
            .map_err(|e| failure(&context, format!("the terminal could not be started: {e}")))?
            .map_err(|message| failure(&context, message))?;
        let Running {
            guard,
            master,
            mut output,
            input,
            mut exit,
        } = started;
        let TermIo {
            input: mut user,
            output: sink,
        } = io;
        sink.opened();
        // Told once, in words, before anything the shell prints.
        if !greeting.is_empty() {
            sink.bytes(greeting.as_bytes());
        }
        let status = loop {
            tokio::select! {
                chunk = output.recv() => match chunk {
                    Some(bytes) => sink.bytes(&bytes),
                    // The terminal closed before the status arrived.
                    None => break wait_status(&mut exit).await,
                },
                status = &mut exit => {
                    // Collect what the shell wrote last, then end.
                    let deadline = tokio::time::Instant::now() + DRAIN_AFTER_EXIT;
                    while let Ok(Some(bytes)) = tokio::time::timeout_at(deadline, output.recv()).await {
                        sink.bytes(&bytes);
                    }
                    break status.unwrap_or_else(|_| Err("the exit status was lost".to_owned()));
                }
                item = user.recv(), if input.capacity() > 0 => match item {
                    Some(TermInput::Bytes(bytes)) => {
                        // Room was checked above and this task is the only sender.
                        let _full_or_closed = input.try_send(bytes);
                    }
                    Some(TermInput::Resize(new_size)) => {
                        if let Err(error) = master.resize(pty_size(new_size)) {
                            tracing::warn!(%error, "terminal resize failed");
                        }
                    }
                    None => return Ok(()),
                },
                () = tokio::time::sleep(INPUT_RETRY), if input.capacity() == 0 => {}
            }
        };
        sink.ended(exit_reason(&status, program_is.noun()));
        drop(guard);
        Ok(())
    })
}

async fn wait_status(
    exit: &mut oneshot::Receiver<Result<ExitStatus, String>>,
) -> Result<ExitStatus, String> {
    match tokio::time::timeout(STATUS_WAIT, exit).await {
        Ok(Ok(status)) => status,
        Ok(Err(_)) => Err("the exit status was lost".to_owned()),
        Err(_) => Err("the shell did not report how it ended".to_owned()),
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    //! Provenance: `derived` from the kubectl documentation on merging kubeconfig files (the
    //! first file to set a value wins; the author's reading, not re-fetched while writing) and
    //! from POSIX shell and pty behaviour. The sessions run `/bin/sh -c` scripts against a
    //! fixture kubeconfig list; they never start the user's shell or touch a cluster.
    use super::*;
    use crate::TerminalSession;
    use crate::terminal::{CleanupCell, DEFAULT_TERMINAL_BUFFER, SessionSetup};
    use kubecortex_core::{Clock, TermState, TerminalKind};
    use std::sync::Arc;
    use std::time::{Instant, SystemTime};

    struct Now;

    impl Clock for Now {
        fn now(&self) -> SystemTime {
            std::time::UNIX_EPOCH
        }
    }

    fn ctx(name: &str) -> ContextId {
        ContextId(name.to_owned())
    }

    /// A fresh directory under the system temporary directory, removed on drop. `.0` is the
    /// runtime directory the terminal writes into; `.1` holds the fixture kubeconfig, so the
    /// runtime directory lists only what the terminal put there.
    struct TempDir(PathBuf, PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("kubecortex-api-{name}-{}", std::process::id()));
            let aux = std::env::temp_dir().join(format!(
                "kubecortex-api-{name}-{}-fixture",
                std::process::id()
            ));
            let _stale = std::fs::remove_dir_all(&dir);
            let _stale = std::fs::remove_dir_all(&aux);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::create_dir_all(&aux).unwrap();
            Self(dir, aux)
        }

        fn files(&self) -> Vec<String> {
            std::fs::read_dir(&self.0)
                .unwrap()
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _best_effort = std::fs::remove_dir_all(&self.0);
            let _best_effort = std::fs::remove_dir_all(&self.1);
        }
    }

    /// A plan that runs `script` under `/bin/sh -c`, with the fixture kubeconfig as the user's.
    fn plan(dir: &TempDir, script: &str) -> LocalPlan {
        let kubeconfig = dir.1.join("kube-config");
        std::fs::write(&kubeconfig, bench::KUBECONFIG).unwrap();
        let config = LocalTerminalConfig {
            shell: Some("/bin/sh".into()),
            shell_args: vec!["-c".into(), script.into()],
            runtime_dir: Some(dir.0.clone()),
            user_kubeconfigs: Some(vec![kubeconfig]),
            working_dir: Some(dir.0.clone()),
            environment: None,
        };
        LocalPlan::resolve(&config, &LocalEnv::default(), ctx("staging-eu"))
    }

    fn session(plan: LocalPlan, size: TermSize) -> (tokio::runtime::Runtime, TerminalSession) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let kind = TerminalKind::Local {
            context: plan.context.clone(),
        };
        let session = TerminalSession::spawn(
            SessionSetup {
                handle: Some(runtime.handle()),
                kind,
                capacity: DEFAULT_TERMINAL_BUFFER,
                repaint: Arc::new(|| {}),
                clock: Arc::new(Now),
                cleanup: CleanupCell::new(None),
            },
            move |io| run_local(plan, size, io),
            tracing::Span::none(),
        );
        (runtime, session)
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "timed out: {what}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn text(session: &TerminalSession) -> String {
        String::from_utf8_lossy(&session.read_from(0).bytes).into_owned()
    }

    fn ended_reason(session: &TerminalSession) -> Option<String> {
        match session.state() {
            TermState::Ended { reason, .. } => Some(reason),
            TermState::Connecting
            | TermState::Open
            | TermState::Failed(_)
            | TermState::NoShell(_) => None,
        }
    }

    #[test]
    fn the_plan_comes_from_the_environment_unless_configured() {
        // provenance: derived from the documented defaults: $SHELL, else /bin/sh; the user's
        // kubeconfigs from $KUBECONFIG, else ~/.kube/config; the runtime dir from
        // $XDG_RUNTIME_DIR, else the temporary directory; the start directory is home.
        let env = LocalEnv {
            shell: Some("/usr/bin/zsh".into()),
            kubeconfig: None,
            home: Some("/fixture/home".into()),
            xdg_runtime_dir: Some("/run/user/1000".into()),
            temp_dir: "/tmp".into(),
            path: None,
            zdotdir: None,
        };
        let plan = LocalPlan::resolve(&LocalTerminalConfig::default(), &env, ctx("c"));
        assert_eq!(plan.program, OsString::from("/usr/bin/zsh"));
        assert_eq!(plan.runtime_dir, PathBuf::from("/run/user/1000"));
        assert_eq!(
            plan.user_kubeconfigs,
            [PathBuf::from("/fixture/home/.kube/config")]
        );
        assert_eq!(plan.cwd, Some(PathBuf::from("/fixture/home")));
        let bare = LocalEnv {
            temp_dir: "/tmp".into(),
            ..LocalEnv::default()
        };
        let plan = LocalPlan::resolve(&LocalTerminalConfig::default(), &bare, ctx("c"));
        assert_eq!(plan.program, OsString::from("/bin/sh"));
        assert_eq!(plan.runtime_dir, PathBuf::from("/tmp"));
        assert_eq!(plan.user_kubeconfigs, Vec::<PathBuf>::new());
        let env = LocalEnv {
            shell: Some(OsString::new()),
            ..bare
        };
        let plan = LocalPlan::resolve(&LocalTerminalConfig::default(), &env, ctx("c"));
        assert_eq!(
            plan.program,
            OsString::from("/bin/sh"),
            "an empty $SHELL counts as unset"
        );
    }

    #[test]
    fn the_shell_gets_one_session_kubeconfig_holding_its_context_and_it_is_removed_after() {
        // provenance: derived from the terminal's contract (rule A1: a terminal is bound to the
        // context it was opened for): KUBECONFIG names one file, the session's own, and nothing
        // else. That file says which context to use and holds only that context's cluster and
        // user, with the user's credentials copied in so kubectl can reach it. It has owner-only
        // permissions (0600), and it is gone once the shell has exited. The other context's
        // cluster is not in it.
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("kc-env");
        let script = r#"echo "KC=$KUBECONFIG"; cat "$KUBECONFIG"; echo READY; read x; echo END"#;
        let (_runtime, session) = session(plan(&dir, script), TermSize::default());
        until("READY", || text(&session).contains("READY\r\n"));
        let out = text(&session);
        let kc = out
            .lines()
            .find_map(|l| l.strip_prefix("KC="))
            .unwrap()
            .trim_end()
            .to_owned();
        assert!(!kc.contains(':'), "one file, not a list: {kc}");
        assert!(kc.starts_with(dir.0.to_str().unwrap()), "{kc}");
        let mode = std::fs::metadata(&kc).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(out.contains("current-context: staging-eu\r\n"), "{out}");
        assert!(out.contains("https://127.0.0.1:1"), "{out}");
        assert!(!out.contains("https://127.0.0.1:2"), "{out}");
        assert!(out.contains("fixture-token-not-real"), "{out}");
        assert_eq!(dir.files().len(), 1);
        session.write(b"\r").unwrap();
        until("the shell to be reported as exited", || {
            ended_reason(&session).is_some()
        });
        assert_eq!(
            ended_reason(&session).as_deref(),
            Some("the shell exited with code 0")
        );
        assert!(text(&session).contains("END"));
        assert!(dir.files().is_empty(), "removed before the end is reported");
    }

    #[test]
    fn the_exit_code_is_reported() {
        // provenance: derived from POSIX sh: `exit 3` ends the shell with status 3.
        let dir = TempDir::new("exit-code");
        let (_runtime, session) = session(plan(&dir, "echo bye; exit 3"), TermSize::default());
        until("the end", || ended_reason(&session).is_some());
        assert_eq!(
            ended_reason(&session).as_deref(),
            Some("the shell exited with code 3")
        );
        assert!(text(&session).contains("bye"));
        assert_eq!(session.write(b"x"), Err(crate::TermWriteError::Closed));
    }

    #[test]
    fn typed_input_reaches_the_shell() {
        // provenance: derived from POSIX sh `read`: it takes a line from the terminal; the tty
        // also echoes the typed text.
        let dir = TempDir::new("input");
        let script = r#"echo ready; read line; echo "got:$line""#;
        let (_runtime, session) = session(plan(&dir, script), TermSize::default());
        until("ready", || text(&session).contains("ready"));
        session.write(b"hello\r").unwrap();
        until("the answer", || text(&session).contains("got:hello"));
    }

    #[test]
    fn a_resize_reaches_the_pty() {
        // provenance: derived from POSIX stty: `stty size` prints "rows cols" of the terminal.
        let dir = TempDir::new("resize");
        let script = "stty size; read x; stty size; echo END";
        let (_runtime, session) = session(plan(&dir, script), TermSize::new(100, 30));
        until("first size", || text(&session).contains("30 100\r\n"));
        session.resize(TermSize::new(132, 50)).unwrap();
        // The resize is queued ahead of the line that releases `read`.
        session.write(b"\r").unwrap();
        until("second size", || text(&session).contains("50 132\r\n"));
    }

    #[test]
    fn closing_kills_the_shell_and_removes_the_file() {
        // provenance: derived from rule D4: closing a tab ends what it started. The shell prints
        // its pid and sleeps; after close the process is gone and the file removed.
        let dir = TempDir::new("close");
        let script = r#"echo "PID=$$"; exec sleep 60; echo never"#;
        let (_runtime, mut session) = session(plan(&dir, script), TermSize::default());
        until("pid", || text(&session).contains("PID="));
        assert_eq!(dir.files().len(), 1);
        let out = text(&session);
        let pid: u32 = out
            .lines()
            .find_map(|l| l.strip_prefix("PID="))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        session.close();
        assert_eq!(ended_reason(&session).as_deref(), Some("closed by you"));
        until("the file to be removed", || dir.files().is_empty());
        if cfg!(target_os = "linux") {
            let proc = PathBuf::from(format!("/proc/{pid}"));
            until("the shell to be gone", || {
                // A zombie still has a /proc entry until its parent reaps it: the wait thread does.
                !proc.exists()
            });
        }
        assert!(!text(&session).contains("never"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_shell_that_ignores_hangup_is_still_ended_before_the_file_goes() {
        // provenance: derived from rule D4 and from kill(2)/signal(7): SIGHUP can be ignored
        // (`trap '' HUP`), SIGKILL cannot, so closing must escalate. The generated file goes only
        // after the shell is reaped: a surviving shell whose first KUBECONFIG file vanished would
        // fall through to the user's own current context.
        let dir = TempDir::new("hup");
        let script = r#"trap '' HUP; echo "PID=$$"; read x; echo never"#;
        let (_runtime, mut session) = session(plan(&dir, script), TermSize::default());
        until("pid", || text(&session).contains("PID="));
        let pid: u32 = text(&session)
            .lines()
            .find_map(|l| l.strip_prefix("PID="))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let proc = PathBuf::from(format!("/proc/{pid}"));
        assert!(proc.exists());
        session.close();
        until("the file to be removed", || dir.files().is_empty());
        assert!(
            !proc.exists(),
            "the file was removed while the shell still ran"
        );
        assert!(!text(&session).contains("never"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_shell_that_exits_on_hangup_with_a_background_job_is_ended() {
        // provenance: derived from rule D4: closing sends the shell SIGHUP; a non-interactive
        // sh dies of it and leaves its background job to init (an interactive bash or zsh
        // forwards the hangup to its jobs; that is the shell's own contract, as in any terminal
        // emulator). The shell itself is gone and the file removed.
        let dir = TempDir::new("bg");
        let script = r#"sleep 3 & echo "PID=$$"; wait"#;
        let (_runtime, mut session) = session(plan(&dir, script), TermSize::default());
        until("pid", || text(&session).contains("PID="));
        let pid: u32 = text(&session)
            .lines()
            .find_map(|l| l.strip_prefix("PID="))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        session.close();
        until("the file to be removed", || dir.files().is_empty());
        assert!(!PathBuf::from(format!("/proc/{pid}")).exists());
    }

    #[test]
    fn dropping_the_session_kills_the_shell_and_removes_the_file() {
        // provenance: derived from rule D4: dropping a session closes it.
        let dir = TempDir::new("drop");
        let (runtime, session) = session(plan(&dir, "exec sleep 60"), TermSize::default());
        until("the file", || dir.files().len() == 1);
        drop(session);
        until("the file to be removed", || dir.files().is_empty());
        drop(runtime);
    }

    #[test]
    fn a_shell_that_cannot_start_is_failed_with_a_reason_and_leaves_no_file() {
        // provenance: derived from rule A1 and A2: a tab that cannot start says why and never
        // looks open; nothing is left in the runtime directory.
        let dir = TempDir::new("nostart");
        let mut p = plan(&dir, "true");
        p.program = "/nonexistent/lens-test-shell".into();
        let (_runtime, session) = session(p, TermSize::default());
        until("failure", || {
            matches!(session.state(), TermState::Failed(_))
        });
        let TermState::Failed(error) = session.state() else {
            return;
        };
        assert!(
            error.message.contains("/nonexistent/lens-test-shell"),
            "{}",
            error.message
        );
        assert!(error.message.contains("$SHELL"), "{}", error.message);
        assert_eq!(dir.files(), Vec::<String>::new());
    }

    #[test]
    fn an_unwritable_runtime_directory_is_failed_with_the_directory_named() {
        // provenance: derived from rule A1: when the kubeconfig cannot be written, no shell is
        // started (it would target the wrong context) and the error names the directory.
        let dir = TempDir::new("nodir");
        let mut p = plan(&dir, "true");
        p.runtime_dir = dir.0.join("missing");
        let (_runtime, session) = session(p, TermSize::default());
        until("failure", || {
            matches!(session.state(), TermState::Failed(_))
        });
        let TermState::Failed(error) = session.state() else {
            return;
        };
        assert!(error.message.contains("missing"), "{}", error.message);
        assert!(
            error.message.contains("XDG_RUNTIME_DIR"),
            "{}",
            error.message
        );
    }

    #[test]
    fn two_terminals_do_not_share_a_directory() {
        // provenance: derived from the directory naming: each session's id is its own, and
        // `create_dir` never reuses a name; a dropped scope takes its directory with it.
        let dir = TempDir::new("two");
        let kubeconfig = dir.1.join("kube-config");
        std::fs::write(&kubeconfig, bench::KUBECONFIG).unwrap();
        let a = Scope::create_in(
            &dir.0,
            1,
            "staging-eu",
            None,
            std::slice::from_ref(&kubeconfig),
            false,
        )
        .unwrap();
        let b = Scope::create_in(&dir.0, 2, "staging-eu", None, &[kubeconfig], false).unwrap();
        assert_ne!(a.dir, b.dir);
        assert_eq!(dir.files().len(), 2);
        drop(a);
        assert_eq!(dir.files().len(), 1);
        drop(b);
        assert_eq!(dir.files(), Vec::<String>::new());
    }
}

/// The fixtures of the local-terminal tests: a kubeconfig with two contexts, stand-in `kubectl`
/// and `helm` that print what they were run with, and a home directory. A terminal under test
/// gets its `HOME` and `PATH` from here, never from the machine (rule E4), so no test reads the
/// owner's rc files or reaches a cluster.
#[cfg(test)]
pub(crate) mod bench {
    use super::{LocalEnv, LocalPlan, LocalTerminalConfig, run_local};
    use crate::TerminalSession;
    use crate::terminal::{CleanupCell, DEFAULT_TERMINAL_BUFFER, SessionSetup};
    use kubecortex_core::{Clock, ContextId, TermSize, TerminalKind};
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime};

    /// The context the terminal is bound to.
    pub(crate) const CONTEXT: &str = "staging-eu";

    /// Two contexts, `staging-eu` (the terminal's) and `elsewhere`, each on its own cluster. The
    /// user's token is a fixture, not a credential.
    pub(crate) const KUBECONFIG: &str = r"apiVersion: v1
kind: Config
current-context: staging-eu
clusters:
- name: staging
  cluster:
    server: https://127.0.0.1:1
- name: other
  cluster:
    server: https://127.0.0.1:2
users:
- name: ops
  user:
    token: fixture-token-not-real
contexts:
- name: staging-eu
  context:
    cluster: staging
    user: ops
- name: elsewhere
  context:
    cluster: other
    user: ops
";

    /// A directory of fixtures, removed on drop.
    pub(crate) struct Bench {
        dir: PathBuf,
        pub(crate) kubeconfig: PathBuf,
        pub(crate) home: PathBuf,
        real: PathBuf,
    }

    impl Bench {
        /// A fresh bench for the test called `name`.
        pub(crate) fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "kubecortex-api-bench-{name}-{}",
                std::process::id()
            ));
            let _stale = std::fs::remove_dir_all(&dir);
            let kubeconfig = dir.join("kube-config");
            let home = dir.join("home");
            let real = dir.join("real");
            std::fs::create_dir_all(&home).unwrap();
            std::fs::create_dir_all(&real).unwrap();
            std::fs::write(&kubeconfig, KUBECONFIG).unwrap();
            write_stand_in(&real, "kubectl");
            write_stand_in(&real, "helm");
            Self {
                dir,
                kubeconfig,
                home,
                real,
            }
        }

        /// The environment a terminal of this bench resolves against: the bench's home, and a
        /// `PATH` with the stand-in tools first.
        pub(crate) fn env(&self) -> LocalEnv {
            let system = std::env::var_os("PATH").unwrap_or_default();
            let mut entries = vec![self.real.clone()];
            entries.extend(std::env::split_paths(&system));
            LocalEnv {
                home: Some(self.home.clone()),
                path: std::env::join_paths(entries).ok(),
                temp_dir: self.dir.clone(),
                ..LocalEnv::default()
            }
        }

        /// A configuration for a terminal of this bench running `shell` (the default shell when
        /// `None`).
        pub(crate) fn config(&self, shell: Option<&str>) -> LocalTerminalConfig {
            LocalTerminalConfig {
                shell: shell.map(OsString::from),
                shell_args: Vec::new(),
                runtime_dir: Some(self.dir.clone()),
                user_kubeconfigs: Some(vec![self.kubeconfig.clone()]),
                working_dir: Some(self.home.clone()),
                environment: Some(self.env()),
            }
        }

        /// The plan for a terminal of this bench running `shell`.
        pub(crate) fn plan(&self, shell: Option<&str>) -> LocalPlan {
            LocalPlan::resolve(
                &self.config(shell),
                &self.env(),
                ContextId(CONTEXT.to_owned()),
            )
        }

        /// Writes `text` to `name` in the bench's home directory, as an rc file. Only the
        /// Unix typed tests use rc files.
        #[cfg(unix)]
        pub(crate) fn home_file(&self, name: &str, text: &str) {
            std::fs::write(self.home.join(name), text).unwrap();
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _best_effort = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A stand-in tool that prints the name it was run as, its `KUBECONFIG` and its arguments.
    /// A line that starts `REAL-` means the real tool was reached.
    fn write_stand_in(real: &Path, tool: &str) {
        #[cfg(unix)]
        {
            crate::test_program::write(
                &real.join(tool),
                &format!(
                    "#!/bin/sh\nprintf 'REAL-{tool} KUBECONFIG=%s args=%s\\n' \"$KUBECONFIG\" \"$*\"\n"
                ),
            );
        }
        #[cfg(windows)]
        std::fs::write(
            real.join(format!("{tool}.cmd")),
            format!("@echo off\r\necho REAL-{tool} KUBECONFIG=%KUBECONFIG% args=%*\r\n"),
        )
        .unwrap();
    }

    struct Now;

    impl Clock for Now {
        fn now(&self) -> SystemTime {
            SystemTime::UNIX_EPOCH
        }
    }

    /// A local terminal session for `plan`, on a runtime of its own. Keep both alive while it
    /// runs.
    pub(crate) fn start(plan: LocalPlan) -> (tokio::runtime::Runtime, TerminalSession) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let kind = TerminalKind::Local {
            context: plan.context.clone(),
        };
        let session = TerminalSession::spawn(
            SessionSetup {
                handle: Some(runtime.handle()),
                kind,
                capacity: DEFAULT_TERMINAL_BUFFER,
                repaint: Arc::new(|| {}),
                clock: Arc::new(Now),
                cleanup: CleanupCell::new(None),
            },
            move |io| run_local(plan, TermSize::new(200, 50), io),
            tracing::Span::none(),
        );
        (runtime, session)
    }

    /// What the terminal has printed so far.
    pub(crate) fn text(session: &TerminalSession) -> String {
        String::from_utf8_lossy(&session.read_from(0).bytes).into_owned()
    }

    /// The cursor-position query (`ESC[6n`) a shell sends and waits on. The app's grid answers it
    /// (`kubecortex-core`, `take_replies`); the tests answer it as a terminal does, at 1;1.
    const CURSOR_QUERY: &str = "\x1b[6n";
    const CURSOR_REPLY: &[u8] = b"\x1b[1;1R";

    /// Counts the queries the terminal has printed and answers each one once.
    #[derive(Default)]
    pub(crate) struct Replies(usize);

    impl Replies {
        /// Answers every query printed so far that has not been answered.
        pub(crate) fn answer(&mut self, session: &TerminalSession) {
            let asked = text(session).matches(CURSOR_QUERY).count();
            while self.0 < asked {
                session.write(CURSOR_REPLY).unwrap();
                self.0 += 1;
            }
        }
    }

    /// Waits until `done` holds, or fails naming `what`. Windows starts PowerShell slowly under
    /// `ConPTY`, so it has longer.
    pub(crate) fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        let limit = Duration::from_secs(if cfg!(windows) { 60 } else { 20 });
        while !done() {
            assert!(start.elapsed() < limit, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The line that makes the shell print `DONE-<n>-4`, and that text.
    fn sentinel(n: u32) -> (String, String) {
        let echo = if cfg!(windows) {
            format!("echo DONE-{n}-$(2+2)")
        } else {
            format!("echo DONE-{n}-$((2+2))")
        };
        (echo, format!("DONE-{n}-4"))
    }

    /// Types `line` into the terminal, then a sentinel line, and waits for the sentinel's answer:
    /// by then the shell has read and run what was typed before it. `n` must differ per call.
    pub(crate) fn run_typed(session: &TerminalSession, replies: &mut Replies, line: &str, n: u32) {
        let (echo, answer) = sentinel(n);
        // Windows: PowerShell asks for the cursor before it reads input. Answer it before anything
        // is typed; when no query comes, typing goes ahead and the wait below answers it.
        if cfg!(windows) {
            let settle = Instant::now();
            while replies.0 == 0 && settle.elapsed() < Duration::from_secs(5) {
                replies.answer(session);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        session.write(format!("{line}\r").as_bytes()).unwrap();
        session.write(format!("{echo}\r").as_bytes()).unwrap();
        until(&format!("the shell to answer {answer}"), || {
            replies.answer(session);
            text(session).contains(answer.as_str())
        });
    }

    /// The `KUBECONFIG` a stand-in tool was run with, from the first line the real tool printed.
    pub(crate) fn kubeconfig_seen_by_real_tool(said: &str) -> Option<String> {
        let line = said.lines().find(|l| l.contains("REAL-"))?;
        let after = line.split("KUBECONFIG=").nth(1)?;
        Some(after.split(" args=").next()?.to_owned())
    }

    /// The text a refusal says, for a flag or verb the guards refused.
    pub(crate) fn refusal(said: &str, what: &str) -> bool {
        said.contains(&format!("\"{what}\" is not available here"))
    }
}

#[cfg(all(test, unix))]
mod typed_tests {
    //! The local terminal, typed into: what the reader types reaches the shell the terminal runs,
    //! and a kubectl or helm aimed at another context is refused. Provenance: derived from the
    //! guards' own rules (`terminal_scope`: a flag or `config` verb naming another cluster is
    //! refused, and what is left reaches the real tool with the session's kubeconfig) and from
    //! the shell's lookup order (functions and aliases before `PATH`). The shell is bash, read
    //! from a temporary `HOME`; the tools are stand-ins.
    use super::bench::{Bench, CONTEXT, Replies, refusal, run_typed, start, text};
    use kubecortex_core::TermState;

    #[test]
    fn kubectl_and_helm_aimed_at_another_context_are_refused_in_a_local_terminal() {
        let bench = Bench::new("refused");
        let (_runtime, session) = start(bench.plan(Some("/bin/bash")));
        let mut replies = Replies::default();
        run_typed(&session, &mut replies, "", 0);
        run_typed(
            &session,
            &mut replies,
            "kubectl --context elsewhere get pods",
            1,
        );
        run_typed(
            &session,
            &mut replies,
            "kubectl config use-context elsewhere",
            2,
        );
        run_typed(
            &session,
            &mut replies,
            "helm --kube-context elsewhere list",
            3,
        );
        let said = text(&session);
        assert!(refusal(&said, "--context"), "{said}");
        assert!(refusal(&said, "config use-context"), "{said}");
        assert!(refusal(&said, "--kube-context"), "{said}");
        assert!(
            said.contains(&format!("bound to {CONTEXT}")),
            "the refusal names the bound context: {said}"
        );
        assert!(
            !said.contains("REAL-"),
            "a stand-in tool was reached: {said}"
        );
        assert!(matches!(session.state(), TermState::Open));
    }

    #[test]
    fn a_kubectl_function_in_the_rc_file_does_not_step_round_the_guard() {
        // The reader's own rc file defines kubectl; the shell looks a function up before PATH.
        let bench = Bench::new("rc-function");
        bench.home_file(".bashrc", "kubectl() { echo RC-FUNCTION \"$@\"; }\n");
        let (_runtime, session) = start(bench.plan(Some("/bin/bash")));
        let mut replies = Replies::default();
        run_typed(&session, &mut replies, "", 0);
        run_typed(
            &session,
            &mut replies,
            "kubectl --context elsewhere get pods",
            1,
        );
        let said = text(&session);
        assert!(refusal(&said, "--context"), "{said}");
        assert!(!said.contains("RC-FUNCTION --context"), "{said}");
        assert!(!said.contains("REAL-"), "{said}");
    }

    #[test]
    fn an_ordinary_kubectl_reaches_the_real_tool_with_only_the_session_kubeconfig() {
        let bench = Bench::new("ordinary");
        let (_runtime, session) = start(bench.plan(Some("/bin/bash")));
        let mut replies = Replies::default();
        run_typed(&session, &mut replies, "", 0);
        run_typed(&session, &mut replies, "kubectl get pods", 1);
        let said = text(&session);
        assert!(said.contains("REAL-kubectl"), "{said}");
        assert!(said.contains("args=get pods"), "{said}");
        let kubeconfig = super::bench::kubeconfig_seen_by_real_tool(&said)
            .unwrap_or_else(|| panic!("no KUBECONFIG seen: {said}"));
        assert!(
            !kubeconfig.contains(':'),
            "the tool sees one file, not the user's list: {kubeconfig}"
        );
        assert_ne!(
            std::path::Path::new(&kubeconfig),
            bench.kubeconfig.as_path(),
            "the tool does not see the user's own file"
        );
    }
}

/// The local terminal's own contract, on either OS: the banner is printed, and a context that the
/// kubeconfig does not hold is refused, not started. Provenance: derived from rules A1 and A2 (a tab
/// that cannot start is Failed with its reason) and from the banner's wording in `terminal_scope`.
#[cfg(test)]
mod session_tests {
    use super::bench::{Bench, start, text, until};
    use kubecortex_core::{ContextId, TermState};

    fn shell() -> Option<&'static str> {
        if cfg!(windows) {
            None
        } else {
            Some("/bin/bash")
        }
    }

    #[test]
    fn the_banner_names_the_context_before_the_shell_prints_anything_of_its_own() {
        let bench = Bench::new("banner");
        let (_runtime, session) = start(bench.plan(shell()));
        let banner = kubecortex_streams::terminal_scope::banner(super::bench::CONTEXT, None, false);
        until("the banner", || text(&session).contains(&banner));
        let said = text(&session);
        // The shell's own cursor query, where it asks one, comes after the banner.
        if let Some(query) = said.find("\x1b[6n") {
            assert!(said.find(&banner).is_some_and(|at| at < query), "{said}");
        }
    }

    #[test]
    fn a_context_the_kubeconfig_does_not_hold_is_refused_and_not_started() {
        let bench = Bench::new("absent-context");
        let mut plan = bench.plan(shell());
        plan.context = ContextId("not-in-the-kubeconfig".to_owned());
        let (_runtime, session) = start(plan);
        until("the refusal", || {
            matches!(session.state(), TermState::Failed(_))
        });
        let TermState::Failed(error) = session.state() else {
            panic!("expected Failed, got {:?}", session.state());
        };
        assert!(
            error.message.contains("not-in-the-kubeconfig"),
            "{}",
            error.message
        );
    }
}

#[cfg(all(test, windows))]
mod windows_typed_tests {
    //! The Windows counterpart of `typed_tests`: the terminal runs PowerShell, which the start
    //! script gives the same kubectl and helm guards. Provenance: derived from terminal_scope's
    //! PowerShell guard rules, the same rules as the POSIX guards. Not run on the author's
    //! machine; the Windows CI job is what runs these.
    use super::bench::{Bench, Replies, refusal, run_typed, start, text};

    #[test]
    fn kubectl_and_helm_aimed_at_another_context_are_refused_in_a_powershell_terminal() {
        let bench = Bench::new("ps-refused");
        let (_runtime, session) = start(bench.plan(None));
        let mut replies = Replies::default();
        run_typed(&session, &mut replies, "", 0);
        run_typed(
            &session,
            &mut replies,
            "kubectl --context elsewhere get pods",
            1,
        );
        run_typed(
            &session,
            &mut replies,
            "kubectl config use-context elsewhere",
            2,
        );
        run_typed(
            &session,
            &mut replies,
            "helm --kube-context elsewhere list",
            3,
        );
        let said = text(&session);
        assert!(refusal(&said, "--context"), "{said}");
        assert!(refusal(&said, "config use-context"), "{said}");
        assert!(refusal(&said, "--kube-context"), "{said}");
        assert!(
            !said.contains("REAL-"),
            "a stand-in tool was reached: {said}"
        );
    }

    /// Ported from terminal::tests (TerminalManager, removed): PowerShell runs what is typed.
    #[test]
    fn a_typed_command_runs_in_the_powershell_and_its_output_arrives() {
        let bench = Bench::new("ps-round-trip");
        let (_runtime, session) = start(bench.plan(None));
        let mut replies = Replies::default();
        run_typed(
            &session,
            &mut replies,
            "Write-Output ('kubecortex-pty-result:' + (20+22))",
            0,
        );
        let said = text(&session);
        assert!(said.contains("kubecortex-pty-result:42"), "{said}");
    }

    /// Ported from terminal::tests (TerminalManager, removed): a command that fails does not take
    /// the PowerShell away. `run_typed` checks that the next line is still answered.
    #[test]
    fn a_failing_command_still_leaves_the_powershell() {
        let bench = Bench::new("ps-failing");
        let (_runtime, session) = start(bench.plan(None));
        let mut replies = Replies::default();
        run_typed(&session, &mut replies, "kubecortex-no-such-command-820", 0);
    }

    #[test]
    fn an_ordinary_kubectl_reaches_the_real_tool_with_only_the_session_kubeconfig() {
        let bench = Bench::new("ps-ordinary");
        let (_runtime, session) = start(bench.plan(None));
        let mut replies = Replies::default();
        run_typed(&session, &mut replies, "", 0);
        run_typed(&session, &mut replies, "kubectl get pods", 1);
        let said = text(&session);
        assert!(said.contains("REAL-kubectl"), "{said}");
        let kubeconfig = super::bench::kubeconfig_seen_by_real_tool(&said)
            .unwrap_or_else(|| panic!("no KUBECONFIG seen: {said}"));
        assert!(
            !kubeconfig.contains(';'),
            "the tool sees one file, not the user's list: {kubeconfig}"
        );
    }
}
