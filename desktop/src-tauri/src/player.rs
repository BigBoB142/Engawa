use crate::database::{Db, History};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    sync::atomic::{AtomicIsize, Ordering},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, ReadHalf, WriteHalf},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    process::{Child, Command},
    sync::{watch, Mutex},
    time::{sleep, timeout, timeout_at},
};
use url::Url;

const START_WAIT: Duration = Duration::from_secs(6);
const IPC_TIMEOUT: Duration = Duration::from_millis(1200);
const POLL_DELAY: Duration = Duration::from_millis(350);
const MAX_FRAME: usize = 512 * 1024;
const OBSERVED: &[&str] = &[
    "duration",
    "pause",
    "volume",
    "speed",
    "track-list",
    "paused-for-cache",
];

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayRequest {
    pub key: String,
    pub title: String,
    pub media: String,
    pub restart: bool,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Playback {
    key: String,
    phase: &'static str,
    position: f64,
    duration: f64,
    paused: bool,
    buffering: bool,
    volume: f64,
    speed: f64,
    tracks: Vec<Value>,
    error: Option<String>,
    warning: Option<String>,
}

pub struct Player {
    inner: Mutex<Option<Session>>,
    snapshot: watch::Sender<Playback>,
    surface: AtomicIsize,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            inner: Mutex::new(None),
            snapshot: watch::Sender::new(idle()),
            surface: AtomicIsize::new(0),
        }
    }
}

fn idle() -> Playback {
    Playback {
        phase: "idle",
        ..Default::default()
    }
}

impl Player {
    async fn sample(&self, db: &Db) {
        if let Some(session) = self.inner.lock().await.as_mut() {
            session.tick(db).await;
            self.snapshot.send_replace(session.status.clone());
            if session.terminal() {
                session.shutdown().await;
            }
        }
    }

    fn status(&self) -> Playback {
        // Reading the last published state never takes the session/IPC mutex.
        self.snapshot.borrow().clone()
    }
}

struct Ipc {
    reader: BufReader<ReadHalf<NamedPipeClient>>,
    line: Vec<u8>,
    writer: WriteHalf<NamedPipeClient>,
}

struct Session {
    req: PlayRequest,
    child: Child,
    job: Option<OwnedHandle>,
    ipc: Option<Ipc>,
    seq: u64,
    status: Playback,
    since: Instant,
    last_save: Instant,
    sampled: bool,
    dirty: bool,
    buffering_since: Option<Instant>,
}

fn mpv_job(child: &Child) -> std::io::Result<OwnedHandle> {
    use windows_sys::Win32::System::JobObjects::*;
    let process = child
        .raw_handle()
        .ok_or(std::io::Error::other("mpv process unavailable"))?;
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut options = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    options.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&options as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&options) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, process) == 0
    } {
        return Err(std::io::Error::last_os_error());
    }
    Ok(handle)
}

async fn read_frame<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    line: &mut Vec<u8>,
) -> std::io::Result<()> {
    line.clear();
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let end = chunk.iter().position(|&b| b == b'\n');
        let amount = end.map_or(chunk.len(), |pos| pos + 1);
        if line.len() + amount > MAX_FRAME {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        line.extend_from_slice(&chunk[..amount]);
        reader.consume(amount);
        if end.is_some() {
            return Ok(());
        }
    }
}

fn valid_time(value: f64) -> bool {
    value.is_finite() && (0.0..=1_000_000_000.0).contains(&value)
}

impl Session {
    fn new(
        req: PlayRequest,
        start: f64,
        child: Child,
        job: OwnedHandle,
        connection: NamedPipeClient,
    ) -> Self {
        let (reader, writer) = tokio::io::split(connection);
        let status = Playback {
            key: req.key.clone(),
            phase: "loading",
            position: start,
            volume: 100.0,
            speed: 1.0,
            ..Default::default()
        };
        Self {
            req,
            child,
            job: Some(job),
            ipc: Some(Ipc {
                reader: BufReader::new(reader),
                writer,
                line: Vec::new(),
            }),
            seq: 0,
            status,
            since: Instant::now(),
            last_save: Instant::now(),
            sampled: false,
            dirty: false,
            buffering_since: None,
        }
    }

    fn terminal(&self) -> bool {
        matches!(self.status.phase, "ended" | "error")
    }

    async fn call(&mut self, command: Value) -> Result<Value, String> {
        self.call_until(command, tokio::time::Instant::now() + IPC_TIMEOUT)
            .await
    }

    async fn call_until(
        &mut self,
        command: Value,
        deadline: tokio::time::Instant,
    ) -> Result<Value, String> {
        if self.terminal() {
            return Err("Повторно откройте видео.".into());
        }
        self.seq += 1;
        let seq = self.seq;
        let mut bytes = serde_json::to_vec(&json!({"command":command,"request_id":seq}))
            .map_err(|_| "Некорректная команда MPV.")?;
        bytes.push(b'\n');
        let disconnected = || std::io::Error::from(std::io::ErrorKind::NotConnected);
        let response = timeout_at(deadline, async {
            self.ipc
                .as_mut()
                .ok_or_else(disconnected)?
                .writer
                .write_all(&bytes)
                .await?;
            loop {
                let ipc = self.ipc.as_mut().ok_or_else(disconnected)?;
                read_frame(&mut ipc.reader, &mut ipc.line).await?;
                let row = serde_json::from_slice::<Value>(&ipc.line)
                    .map_err(|_| std::io::ErrorKind::InvalidData)?;
                self.event(&row);
                if row["request_id"] == seq {
                    break Ok::<_, std::io::Error>(row);
                }
            }
        })
        .await;
        match response {
            Ok(Ok(row)) if row["error"] == "success" => Ok(row["data"].clone()),
            Ok(Ok(_)) => Err("MPV не смог выполнить команду.".into()),
            Ok(Err(_)) => {
                self.ipc = None;
                self.fail("Связь с MPV прервана. Попробуйте открыть видео снова.");
                Err("Связь с MPV прервана.".into())
            }
            Err(_) => {
                // A cancelled frame may be incomplete. Never reuse this connection.
                self.ipc = None;
                self.fail("MPV не отвечает. Попробуйте открыть видео снова.");
                Err("MPV не отвечает.".into())
            }
        }
    }

    fn event(&mut self, row: &Value) {
        if self.terminal() {
            return;
        }
        if row["event"] == "property-change" {
            let data = &row["data"];
            match row["name"].as_str() {
                Some("duration") => {
                    if let Some(value) = data.as_f64().filter(|&value| valid_time(value)) {
                        self.dirty |= self.status.duration != value;
                        self.status.duration = value;
                    }
                }
                Some("pause") => {
                    if let Some(value) = data.as_bool() {
                        self.status.paused = value;
                    }
                }
                Some("volume") => {
                    if let Some(value) = data.as_f64() {
                        self.status.volume = value;
                    }
                }
                Some("speed") => {
                    if let Some(value) = data.as_f64() {
                        self.status.speed = value;
                    }
                }
                Some("track-list") => {
                    self.status.tracks = data
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|t| t["type"] == "audio" || t["type"] == "sub")
                        .cloned()
                        .collect();
                }
                Some("paused-for-cache") => {
                    if data.as_bool() == Some(true) {
                        self.buffering_since.get_or_insert_with(Instant::now);
                    } else {
                        self.buffering_since = None;
                    }
                }
                _ => {}
            }
            return;
        }
        if row["event"] != "end-file" {
            return;
        }
        if row["reason"] == "eof" && self.sampled {
            self.status.phase = "ended";
            self.status.position = self.status.duration.max(self.status.position);
            self.status.buffering = false;
            self.dirty = true;
        } else if row["reason"] == "eof" || row["reason"] == "error" {
            self.fail("Не удалось воспроизвести видео. Проверьте файл или подключение и попробуйте снова.");
        }
    }

    fn fail(&mut self, msg: &str) {
        if !self.terminal() {
            self.status.phase = "error";
            self.status.buffering = false;
            self.status.error = Some(msg.into());
            eprintln!("event=mpv_playback_failed");
        }
    }

    async fn refresh(&mut self) {
        if self.terminal() {
            return;
        }
        if !matches!(self.child.try_wait(), Ok(None)) {
            self.fail("MPV завершился. Попробуйте открыть видео снова.");
            return;
        }
        // One round trip per sample, also acting as a liveness check while paused.
        let position = self.call(json!(["get_property", "time-pos"])).await;
        if self.terminal() {
            return;
        }
        if let Some(value) = position
            .ok()
            .and_then(|row| row.as_f64())
            .filter(|&value| valid_time(value))
        {
            self.dirty |= !self.sampled || self.status.position != value;
            self.sampled = true;
            self.status.position = value;
            self.status.phase = "ready";
        } else if self.status.phase == "loading" && self.since.elapsed() > Duration::from_secs(22) {
            self.fail("Источник слишком долго не отвечает. Повторите попытку или выберите другой.");
            return;
        }
        self.status.buffering = self.sampled && self.buffering_since.is_some();
        if self.status.buffering
            && self
                .buffering_since
                .is_some_and(|since| since.elapsed() > Duration::from_secs(30))
        {
            self.fail("Видео перестало загружаться. Проверьте подключение и повторите попытку.");
        }
    }

    fn save(&mut self, db: &Db) {
        if !self.sampled || !self.dirty {
            return;
        }
        self.last_save = Instant::now();
        let result = db.save(&History {
            key: self.req.key.clone(),
            title: self.req.title.clone(),
            media: self.req.media.clone(),
            position: self.status.position,
            duration: self.status.duration,
            completed: self.status.phase == "ended",
            updated_at: 0,
        });
        if result.is_err() {
            if self.status.warning.is_none() {
                eprintln!("event=history_write_failed");
            }
            self.status.warning = Some("Не удалось сохранить позицию просмотра.".into());
        } else {
            self.dirty = false;
            self.status.warning = None;
        }
    }

    async fn tick(&mut self, db: &Db) {
        let phase = self.status.phase;
        self.refresh().await;
        if phase != self.status.phase
            || (self.terminal() && self.job.is_some())
            || self.last_save.elapsed() >= Duration::from_secs(4)
        {
            self.save(db);
        }
    }

    async fn shutdown(&mut self) {
        self.ipc = None;
        if self.job.take().is_some() {
            // Closing the job terminates mpv and its descendants.
            let _ = timeout(Duration::from_secs(1), self.child.wait()).await;
        }
    }

    async fn stop(mut self, db: &Db) -> Result<(), String> {
        self.refresh().await;
        // A stop (including window close) flushes the last valid sample.
        self.shutdown().await;
        self.save(db);
        self.status.warning.map_or(Ok(()), Err)
    }
}

pub async fn monitor(app: AppHandle) {
    loop {
        sleep(POLL_DELAY).await;
        let player = app.state::<Player>();
        let db = app.state::<Db>();
        player.sample(&db).await;
    }
}

fn video_path(app: &AppHandle, media: &str) -> Result<String, String> {
    if media == "engawa:reel" {
        let path = app
            .path()
            .resolve("resources/reel.mp4", tauri::path::BaseDirectory::Resource)
            .map_err(|e| e.to_string())?;
        #[cfg(debug_assertions)]
        let path = if path.is_file() {
            path
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/reel.mp4")
        };
        if !path.is_file() {
            return Err("Ролик демозала отсутствует в установке.".into());
        }
        return Ok(path.to_string_lossy().into_owned());
    }
    if let Ok(url) = Url::parse(media) {
        if crate::catalog::valid_https(media) {
            return Ok(url.to_string());
        }
    }
    let p = Path::new(media);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if local_disk(p)
        && p.is_file()
        && matches!(
            ext.as_str(),
            "mkv"
                | "mp4"
                | "webm"
                | "mov"
                | "avi"
                | "m4v"
                | "mpeg"
                | "mpg"
                | "ts"
                | "ogv"
                | "wmv"
                | "flv"
        )
    {
        return Ok(p.to_string_lossy().into_owned());
    }
    Err("Нужен существующий видеофайл или прямая HTTPS-ссылка без авторизации.".into())
}

fn local_disk(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

fn engine(app: &AppHandle) -> Result<PathBuf, String> {
    let bundled = app
        .path()
        .resolve(
            "resources/mpv/mpv.exe",
            tauri::path::BaseDirectory::Resource,
        )
        .ok();
    bundled
        .into_iter()
        .chain(std::env::var_os("ENGAWA_MPV").map(PathBuf::from))
        .chain(
            std::env::var_os("PATH")
                .into_iter()
                .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
                .map(|p| p.join("mpv.exe")),
        )
        .find(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| "MPV не установлен. Используйте сборку с MPV или задайте ENGAWA_MPV.".into())
}

pub fn init(window: &WebviewWindow, player: &Player) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let parent = window.hwnd().map_err(|e| e.to_string())?;
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            parent.0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    player.surface.store(hwnd as isize, Ordering::Release);
    Ok(())
}

#[derive(Deserialize)]
pub struct SurfaceRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    scale: f64,
}

#[tauri::command]
pub fn player_surface(
    window: WebviewWindow,
    player: State<'_, Player>,
    bounds: Option<SurfaceRect>,
) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let raw = player.surface.load(Ordering::Acquire);
    if raw == 0 {
        return Err("Поверхность видео недоступна.".into());
    }
    window
        .run_on_main_thread(move || unsafe {
            let hwnd = raw as windows_sys::Win32::Foundation::HWND;
            if let Some(b) =
                bounds.filter(|b| b.width > 4.0 && b.height > 4.0 && (0.5..=5.0).contains(&b.scale))
            {
                let px = |v: f64| (v * b.scale).round().clamp(0.0, 16000.0) as i32;
                SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    px(b.x),
                    px(b.y),
                    px(b.width),
                    px(b.height),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            } else {
                ShowWindow(hwnd, SW_HIDE);
            }
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn player_open(
    app: AppHandle,
    player: State<'_, Player>,
    db: State<'_, Db>,
    request: PlayRequest,
) -> Result<(), String> {
    if request.key.is_empty()
        || request.key.len() > 2048
        || request.title.len() > 1024
        || request.media.len() > 8192
    {
        return Err("Некорректное описание видео.".into());
    }
    let path = video_path(&app, &request.media)?;
    let exe = engine(&app)?;
    let raw = player.surface.load(Ordering::Acquire);
    if raw == 0 {
        return Err("Поверхность видео недоступна.".into());
    }
    let mut slot = player.inner.lock().await;
    player.snapshot.send_replace(idle());
    if let Some(old) = slot.take() {
        let _ = old.stop(&db).await;
    }
    let start = if request.restart {
        0.0
    } else {
        db.resume(&request.key).unwrap_or_else(|_| {
            eprintln!("event=history_read_failed");
            0.0
        })
    };
    let session = start_session(request, start, exe, path, Some(raw)).await?;
    player.snapshot.send_replace(session.status.clone());
    *slot = Some(session);
    Ok(())
}

async fn start_session(
    request: PlayRequest,
    start: f64,
    exe: PathBuf,
    path: String,
    hwnd: Option<isize>,
) -> Result<Session, String> {
    let remote = path.starts_with("https://");
    let pipe = format!(r"\\.\pipe\engawa-{}", uuid::Uuid::new_v4());
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true).creation_flags(0x08000000).args([
        "--no-config",
        "--load-scripts=no",
        "--ytdl=no",
        "--osc=no",
        "--input-default-bindings=no",
        "--input-vo-keyboard=no",
        "--input-cursor=no",
        "--force-window=yes",
        "--keep-open=no",
        "--idle=yes",
        "--hwdec=auto-safe",
        "--network-timeout=12",
        "--autoload-files=no",
        "--tls-verify=yes",
        "--load-unsafe-playlists=no",
    ]);
    if let Some(raw) = hwnd {
        cmd.args(["--vo=gpu", "--gpu-context=d3d11"])
            .arg(format!("--wid={raw}"));
    } else {
        cmd.args(["--vo=null", "--ao=null", "--hwdec=no"]);
    }
    if remote {
        // mpv parses commas as option separators unless the value uses byte-count quoting.
        const PROTOCOLS: &str = "https,tls,tcp,crypto";
        cmd.arg(format!(
            "--demuxer-lavf-o=protocol_whitelist=%{}%{PROTOCOLS}",
            PROTOCOLS.len()
        ));
    } else {
        cmd.arg("--access-references=no");
    }
    cmd.arg(format!("--input-ipc-server={pipe}"))
        .arg(format!("--start={start:.3}"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Не удалось запустить MPV: {e}"))?;
    let job = mpv_job(&child).map_err(|_| "Не удалось изолировать процесс MPV в Windows.")?;
    let begin = Instant::now();
    let connection = loop {
        if let Ok(connection) = ClientOptions::new().open(&pipe) {
            break connection;
        }
        if !matches!(child.try_wait(), Ok(None)) || begin.elapsed() >= START_WAIT {
            return Err(
                "MPV не открыл канал управления. Проверьте совместимость сборки MPV.".into(),
            );
        }
        sleep(Duration::from_millis(40)).await;
    };
    let mut session = Session::new(request, start, child, job, connection);
    // The IPC pipe must be connected before initiating playback. mpv does not
    // replay end-file events produced before the first client connects.
    let deadline = tokio::time::Instant::now() + 2 * IPC_TIMEOUT;
    for (id, name) in OBSERVED.iter().enumerate() {
        session
            .call_until(json!(["observe_property", id + 1, name]), deadline)
            .await?;
    }
    session
        .call_until(json!(["loadfile", path, "replace"]), deadline)
        .await?;
    Ok(session)
}

#[tauri::command]
pub async fn player_status(player: State<'_, Player>) -> Result<Playback, String> {
    Ok(player.status())
}

#[tauri::command]
pub async fn player_stop(player: State<'_, Player>, db: State<'_, Db>) -> Result<(), String> {
    let mut slot = player.inner.lock().await;
    player.snapshot.send_replace(idle());
    match slot.take() {
        Some(session) => session.stop(&db).await,
        None => Ok(()),
    }
}

#[tauri::command]
pub async fn player_control(
    player: State<'_, Player>,
    action: String,
    value: Value,
) -> Result<(), String> {
    let n = |low: f64, high: f64| {
        value
            .as_f64()
            .filter(|x| x.is_finite() && *x >= low && *x <= high)
            .ok_or("Некорректное значение.")
    };
    let command = match action.as_str() {
        "pause" => json!(["cycle", "pause"]),
        "seek" => json!(["seek", n(0.0, 1000000.0)?, "absolute+exact"]),
        "skip" => json!(["seek", n(-600.0, 600.0)?, "relative+exact"]),
        "volume" => json!(["set_property", "volume", n(0.0, 100.0)?]),
        "speed" => json!(["set_property", "speed", n(0.25, 4.0)?]),
        "audio" | "sub" => {
            let prop = if action == "audio" { "aid" } else { "sid" };
            if action == "sub" && value == "no" {
                json!(["set_property", prop, "no"])
            } else {
                json!([
                    "set_property",
                    prop,
                    value
                        .as_u64()
                        .filter(|id| *id > 0 && *id < 10000)
                        .ok_or("Некорректный номер дорожки.")?
                ])
            }
        }
        "subtitle_file" => {
            let path = Path::new(value.as_str().ok_or("Выберите файл субтитров.")?);
            let ext = path
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !local_disk(path)
                || !path.is_file()
                || !matches!(ext.as_str(), "srt" | "ass" | "ssa" | "vtt" | "sub")
            {
                return Err("Файл субтитров не поддерживается.".into());
            }
            json!(["sub-add", path, "select"])
        }
        _ => return Err("Неизвестная команда плеера.".into()),
    };
    let mut slot = player.inner.lock().await;
    let session = slot.as_mut().ok_or("Видео не открыто.")?;
    let result = session.call(command).await;
    player.snapshot.send_replace(session.status.clone());
    result.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    #[tokio::test]
    async fn ipc_frame_limit_is_checked_before_allocating_the_full_frame() {
        let data = vec![b'a'; 2 * MAX_FRAME];
        const READ_BUFFER: usize = 8192;
        let mut reader = BufReader::with_capacity(READ_BUFFER, data.as_slice());
        let mut frame = Vec::new();
        let error = read_frame(&mut reader, &mut frame).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(frame.len(), MAX_FRAME);
        // Only the fixed-size reader buffer can fetch bytes beyond the limit.
        assert!(reader.get_ref().len() >= MAX_FRAME - READ_BUFFER);
    }

    #[tokio::test]
    async fn ipc_frame_accepts_the_boundary_and_keeps_the_next_line() {
        let mut data = vec![b'a'; MAX_FRAME - 1];
        data.extend_from_slice(b"\n{}\n");
        let mut reader = BufReader::new(data.as_slice());
        let mut frame = Vec::new();
        read_frame(&mut reader, &mut frame).await.unwrap();
        assert_eq!(frame.len(), MAX_FRAME);
        read_frame(&mut reader, &mut frame).await.unwrap();
        assert_eq!(frame, b"{}\n");
    }

    async fn local_pipe_session() -> (Session, BufReader<NamedPipeServer>) {
        let name = format!(r"\\.\pipe\engawa-test-{}", uuid::Uuid::new_v4());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .unwrap();
        let client = ClientOptions::new().open(&name).unwrap();
        server.connect().await.unwrap();
        let child = Command::new("powershell.exe")
            .kill_on_drop(true)
            .creation_flags(0x08000000)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 60",
            ])
            .spawn()
            .unwrap();
        let job = mpv_job(&child).unwrap();
        (
            Session::new(request("engawa:reel"), 0.0, child, job, client),
            BufReader::new(server),
        )
    }

    async fn read_position_probe(peer: &mut BufReader<NamedPipeServer>, id: u64) {
        let mut frame = Vec::new();
        timeout(IPC_TIMEOUT, read_frame(peer, &mut frame))
            .await
            .expect("the monitor did not send its probe")
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&frame).unwrap(),
            json!({"command":["get_property","time-pos"],"request_id":id})
        );
    }

    async fn send_rows(peer: &mut BufReader<NamedPipeServer>, rows: &[Value]) {
        let bytes: Vec<u8> = rows
            .iter()
            .flat_map(|row| serde_json::to_vec(row).unwrap().into_iter().chain([b'\n']))
            .collect();
        peer.get_mut().write_all(&bytes).await.unwrap();
    }

    #[tokio::test]
    async fn slow_ipc_uses_one_probe_and_leaves_status_readable() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let player = Player::default();
        let (session, mut peer) = local_pipe_session().await;
        player.snapshot.send_replace(session.status.clone());
        *player.inner.lock().await = Some(session);
        for id in 1..=2 {
            let response = async {
                read_position_probe(&mut peer, id).await;
                sleep(Duration::from_millis(200)).await;
                assert!(player.inner.try_lock().is_err());
                assert_eq!(player.status().position, (id - 1) as f64);
                send_rows(
                    &mut peer,
                    &[
                        json!({"event":"property-change","name":"duration","data":40}),
                        json!({"event":"property-change","name":"paused-for-cache","data":id == 1}),
                        json!({"request_id":0,"error":"success","data":999}),
                        json!({"request_id":id,"error":"success","data":id}),
                    ],
                )
                .await;
            };
            tokio::join!(player.sample(&db), response);
            let status = player.status();
            assert_eq!(status.position, id as f64);
            assert_eq!(status.duration, 40.0);
            assert_eq!(status.buffering, id == 1);
            assert_eq!(player.inner.lock().await.as_ref().unwrap().seq, id);
        }
    }

    #[tokio::test]
    async fn partial_ipc_frame_times_out_and_preserves_the_last_position() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let player = Player::default();
        let (mut session, mut peer) = local_pipe_session().await;
        session.status.phase = "ready";
        session.status.position = 12.0;
        session.sampled = true;
        session.dirty = true;
        *player.inner.lock().await = Some(session);
        let response = async {
            read_position_probe(&mut peer, 1).await;
            peer.get_mut()
                .write_all(br#"{"request_id":1"#)
                .await
                .unwrap();
        };
        timeout(Duration::from_secs(4), async {
            tokio::join!(player.sample(&db), response);
        })
        .await
        .expect("hung IPC did not recover within the test budget");
        let status = player.status();
        assert_eq!(status.phase, "error");
        assert!(status.error.unwrap().contains("не отвечает"));
        assert_eq!(db.resume("reel").unwrap(), 12.0);
        let mut slot = player.inner.lock().await;
        let session = slot.as_mut().unwrap();
        assert!(session.ipc.is_none() && session.job.is_none());
        assert!(session.child.try_wait().unwrap().is_some());
    }

    #[tokio::test]
    async fn disconnected_ipc_stops_the_process() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let player = Player::default();
        let (session, mut peer) = local_pipe_session().await;
        *player.inner.lock().await = Some(session);
        let response = async {
            read_position_probe(&mut peer, 1).await;
            peer.get_mut().disconnect().unwrap();
        };
        tokio::join!(player.sample(&db), response);
        let status = player.status();
        assert_eq!(status.phase, "error");
        assert!(status.error.unwrap().contains("Связь с MPV прервана"));
        let mut slot = player.inner.lock().await;
        let session = slot.as_mut().unwrap();
        assert!(session.ipc.is_none() && session.job.is_none());
        assert!(session.child.try_wait().unwrap().is_some());
    }

    #[test]
    fn local_inputs_are_drive_paths_only() {
        assert!(local_disk(Path::new(r"C:\Videos\clip.mp4")));
        assert!(!local_disk(Path::new(r"clip.mp4")));
        assert!(!local_disk(Path::new(r"\\server\share\clip.mp4")));
    }

    fn request(media: &str) -> PlayRequest {
        PlayRequest {
            key: "reel".into(),
            title: "Demo".into(),
            media: media.into(),
            restart: false,
        }
    }

    async fn wait_ready(session: &mut Session, db: &Db) {
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            session.tick(db).await;
            if session.status.phase == "ready" {
                return;
            }
            assert!(!session.terminal(), "{:?}", session.status.error);
            assert!(Instant::now() < until, "timed out waiting for playback");
            sleep(Duration::from_millis(80)).await;
        }
    }

    #[tokio::test]
    #[ignore = "set ENGAWA_TEST_MPV to the prepared Windows mpv executable"]
    async fn real_mpv_tracks_seek_cleanup_and_recovery() {
        let exe = PathBuf::from(std::env::var_os("ENGAWA_TEST_MPV").expect("ENGAWA_TEST_MPV"));
        let root = std::env::temp_dir().join(format!("engawa-mpv-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let profile = root.join("profile.sqlite3");
        let media = root.join("Демо — 日本語 [1].mp4");
        let invalid = root.join("invalid.mp4");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/reel.mp4"),
            &media,
        )
        .unwrap();
        std::fs::write(&invalid, b"not a video").unwrap();
        let media = media.to_str().unwrap();
        let mut db = Db::open(&profile).unwrap();
        let mut session = start_session(request(media), 0.0, exe.clone(), media.into(), None)
            .await
            .unwrap();
        wait_ready(&mut session, &db).await;
        assert!(session.status.duration > 40.0);
        let mut tracks = session
            .status
            .tracks
            .iter()
            .filter(|track| track["type"] == "audio");
        assert_eq!(tracks.clone().count(), 2);
        let second = tracks.nth(1).unwrap()["id"].clone();
        let subtitles = session
            .status
            .tracks
            .iter()
            .find(|track| track["type"] == "sub")
            .unwrap()["id"]
            .clone();
        for (name, value) in [
            ("pause", json!(true)),
            ("aid", second.clone()),
            ("sid", subtitles.clone()),
            ("speed", json!(1.5)),
        ] {
            session
                .call(json!(["set_property", name, value]))
                .await
                .unwrap();
        }
        session
            .call(json!(["seek", 12.0, "absolute+exact"]))
            .await
            .unwrap();
        for _ in 0..40 {
            session.tick(&db).await;
            if (session.status.position - 12.0).abs() < 1.0
                && session
                    .status
                    .tracks
                    .iter()
                    .any(|t| t["id"] == subtitles && t["type"] == "sub" && t["selected"] == true)
            {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
        assert!(session.status.paused);
        assert!((session.status.position - 12.0).abs() < 1.0);
        assert_eq!(session.status.speed, 1.5);
        assert!(session
            .status
            .tracks
            .iter()
            .any(|t| t["type"] == "audio" && t["id"] == second && t["selected"] == true));
        assert!(session
            .status
            .tracks
            .iter()
            .any(|t| t["type"] == "sub" && t["id"] == subtitles && t["selected"] == true));
        session.stop(&db).await.unwrap();
        drop(db);
        db = Db::open(&profile).unwrap();
        let position = db.resume("reel").unwrap();
        assert!((position - 12.0).abs() < 1.0);
        assert_eq!(db.history().unwrap().len(), 1);

        let bad = invalid.to_str().unwrap();
        let mut failed = start_session(request(bad), position, exe.clone(), bad.into(), None)
            .await
            .unwrap();
        for _ in 0..60 {
            failed.tick(&db).await;
            if failed.terminal() {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(failed.status.phase, "error");
        failed.shutdown().await;
        assert!(failed.child.try_wait().unwrap().is_some());
        assert_eq!(db.resume("reel").unwrap(), position);

        let mut resumed = start_session(request(media), position, exe, media.into(), None)
            .await
            .unwrap();
        wait_ready(&mut resumed, &db).await;
        assert!((resumed.status.position - position).abs() < 2.0);
        resumed.child.kill().await.unwrap();
        resumed.tick(&db).await;
        assert_eq!(resumed.status.phase, "error");
        resumed.shutdown().await;
        assert!(resumed.job.is_none());
        assert!(db.resume("reel").unwrap() > 10.0);
        drop(resumed);
        drop(failed);
        drop(db);
        std::fs::remove_file(media).unwrap();
        std::fs::remove_file(invalid).unwrap();
        std::fs::remove_file(profile).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
