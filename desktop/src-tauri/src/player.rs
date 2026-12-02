use crate::database::{Db, History};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicIsize, Ordering},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines, ReadHalf, WriteHalf},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    process::{Child, Command},
    sync::Mutex,
    time::{sleep, timeout},
};
use url::Url;

const START_WAIT: Duration = Duration::from_secs(6);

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
    volume: f64,
    speed: f64,
    tracks: Vec<Value>,
    error: Option<String>,
}

pub struct Player {
    inner: Mutex<Option<Session>>,
    surface: AtomicIsize,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            inner: Mutex::new(None),
            surface: AtomicIsize::new(0),
        }
    }
}

struct Session {
    req: PlayRequest,
    start: f64,
    child: Child,
    reader: Lines<BufReader<ReadHalf<NamedPipeClient>>>,
    writer: WriteHalf<NamedPipeClient>,
    seq: u64,
    status: Playback,
    since: Instant,
    last_save: Instant,
}

impl Session {
    async fn call(&mut self, command: Value) -> Result<Value, String> {
        self.seq += 1;
        let seq = self.seq;
        let mut bytes = serde_json::to_vec(&json!({"command":command,"request_id":seq}))
            .map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        timeout(Duration::from_secs(2), async {
            self.writer.write_all(&bytes).await.map_err(|_| "Связь с MPV прервана.")?;
            while let Some(line) = self.reader.next_line().await.map_err(|_| "Связь с MPV прервана.")? {
                if line.len() > 512 * 1024 { return Err("Некорректный ответ MPV.".into()); }
                let Ok(row) = serde_json::from_str::<Value>(&line) else { continue; };
                if row["request_id"] == seq {
                    return if row["error"]=="success" { Ok(row["data"].clone()) } else { Err(row["error"].as_str().unwrap_or("Команда MPV не выполнена.").into()) };
                }
                if row["event"]=="file-loaded" {
                    self.status.phase="ready";
                }
                if row["event"]=="end-file" {
                    if row["reason"]=="eof" {
                        self.status.phase="ended";
                        self.status.position=self.status.duration.max(self.status.position);
                    } else if row["reason"]=="error" {
                        self.fail("Не удалось воспроизвести видео. Проверьте файл или подключение и попробуйте снова.");
                    }
                }
            }
            Err("MPV закрыл соединение.".into())
        }).await.map_err(|_| "MPV не отвечает.".to_string())?
    }

    fn fail(&mut self, msg: &str) {
        self.status.phase = "error";
        self.status.error = Some(msg.into());
    }

    async fn property(&mut self, name: &str) -> Value {
        self.call(json!(["get_property", name]))
            .await
            .unwrap_or(Value::Null)
    }

    async fn refresh(&mut self) {
        if matches!(self.status.phase, "ended" | "error") {
            return;
        }
        if self.child.try_wait().ok().flatten().is_some() {
            self.fail("MPV завершился. Попробуйте открыть видео снова.");
            return;
        }
        let position = self.property("time-pos").await;
        if matches!(self.status.phase, "ended" | "error") {
            return;
        }
        if let Some(value) = position.as_f64() {
            self.status.position = value.max(0.0);
            self.status.phase = "ready";
        } else if self.status.phase == "loading" && self.since.elapsed().as_secs() > 22 {
            self.fail("Источник слишком долго не отвечает. Повторите попытку или выберите другой.");
            return;
        }
        if let Some(value) = self.property("duration").await.as_f64() {
            self.status.duration = value.max(0.0);
        }
        if let Some(value) = self.property("pause").await.as_bool() {
            self.status.paused = value;
        }
        if let Some(value) = self.property("volume").await.as_f64() {
            self.status.volume = value;
        }
        if let Some(value) = self.property("speed").await.as_f64() {
            self.status.speed = value;
        }
        if let Some(values) = self.property("track-list").await.as_array() {
            self.status.tracks = values
                .iter()
                .filter(|t| t["type"] == "audio" || t["type"] == "sub")
                .cloned()
                .collect();
        }
    }

    fn save(&self, db: &Db) -> Result<(), String> {
        if self.status.phase == "loading"
            || (self.status.position < 0.1 && self.status.duration == 0.0)
        {
            return Ok(());
        }
        // A connection failure before decoding a frame must not reset an older position.
        let position = if self.status.phase == "error" && self.status.duration == 0.0 {
            self.start
        } else {
            self.status.position
        };
        db.save(&History {
            key: self.req.key.clone(),
            title: self.req.title.clone(),
            media: self.req.media.clone(),
            position,
            duration: self.status.duration,
            completed: self.status.phase == "ended",
            updated_at: 0,
        })
        .map_err(|e| e.to_string())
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
        if url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
        {
            return Ok(url.to_string());
        }
    }
    let p = Path::new(media);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if p.is_absolute()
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
    if let Some(mut old) = slot.take() {
        old.refresh().await;
        old.save(&db)?;
        let _ = old.child.kill().await;
    }
    let start = if request.restart {
        0.0
    } else {
        db.resume(&request.key).map_err(|e| e.to_string())?
    };
    let pipe = format!(r"\\.\pipe\engawa-{}", uuid::Uuid::new_v4());
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true)
        .creation_flags(0x08000000)
        .args([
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
            "--vo=gpu",
            "--gpu-context=d3d11",
            "--network-timeout=12",
            "--autoload-files=no",
            "--tls-verify=yes",
            "--load-unsafe-playlists=no",
        ])
        .arg(format!("--wid={raw}"))
        .arg(format!("--input-ipc-server={pipe}"))
        .arg(format!("--start={start:.3}"))
        .arg("--")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Не удалось запустить MPV: {e}"))?;
    let begin = Instant::now();
    let connection = loop {
        if let Ok(connection) = ClientOptions::new().open(&pipe) {
            break connection;
        }
        if child.try_wait().ok().flatten().is_some() || begin.elapsed() >= START_WAIT {
            return Err(
                "MPV не открыл канал управления. Проверьте совместимость сборки MPV.".into(),
            );
        }
        sleep(Duration::from_millis(40)).await;
    };
    let (r, writer) = tokio::io::split(connection);
    let status = Playback {
        key: request.key.clone(),
        phase: "loading",
        position: start,
        volume: 100.0,
        speed: 1.0,
        ..Default::default()
    };
    *slot = Some(Session {
        req: request,
        start,
        child,
        reader: BufReader::new(r).lines(),
        writer,
        seq: 0,
        status,
        since: Instant::now(),
        last_save: Instant::now(),
    });
    Ok(())
}

#[tauri::command]
pub async fn player_status(
    player: State<'_, Player>,
    db: State<'_, Db>,
) -> Result<Playback, String> {
    if let Some(s) = player.inner.lock().await.as_mut() {
        let before = s.status.phase;
        s.refresh().await;
        if s.last_save.elapsed().as_secs() >= 4 || before != s.status.phase {
            if !matches!(s.status.phase, "error" | "ended") || before != s.status.phase {
                s.save(&db)?;
            }
            s.last_save = Instant::now();
        }
        return Ok(s.status.clone());
    }
    Ok(Playback {
        phase: "idle",
        ..Default::default()
    })
}

#[tauri::command]
pub async fn player_stop(player: State<'_, Player>, db: State<'_, Db>) -> Result<(), String> {
    if let Some(mut s) = player.inner.lock().await.take() {
        s.refresh().await;
        let saved = s.save(&db);
        let _ = s.child.kill().await;
        saved?;
    }
    Ok(())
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
            if !path.is_absolute()
                || !path.is_file()
                || !matches!(ext.as_str(), "srt" | "ass" | "ssa" | "vtt" | "sub")
            {
                return Err("Файл субтитров не поддерживается.".into());
            }
            json!(["sub-add", path, "select"])
        }
        _ => return Err("Неизвестная команда плеера.".into()),
    };
    player
        .inner
        .lock()
        .await
        .as_mut()
        .ok_or("Видео не открыто.")?
        .call(command)
        .await?;
    Ok(())
}
