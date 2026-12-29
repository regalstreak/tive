//! What is said becomes text, for every app alike: they record, and send it here.
//!
//! One model is chosen for all of them. It is Google's, one that runs on this
//! computer (`ears.rs`), or something that was already here: the sign-in of pi with
//! OpenRouter, or a model that another app has downloaded. Until the user chooses,
//! it is the best of what is here (`best`), and the apps say which one before they
//! send anything, as some of them pass on what is said to a company.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest as _;

use crate::config::write_private;
use crate::ears::Ears;
use crate::hub::{Hub, Msg};
use crate::log;

const GEMINI: &str = "gemini-transcribe-1";
/// What OpenRouter has of Google's, best first.
const ROUTED: [(&str, &str); 2] =
    [("google/gemini-transcribe-1", "Gemini Transcribe 1"), ("google/gemini-3.5-transcribe", "Gemini 3.5 Transcribe")];
const PATIENCE: Duration = Duration::from_secs(90);
/// Names from the project that a model is told, so that it spells them right.
const MOST_WORDS: usize = 200;
/// Of the loudest moment. Below this there was only the hiss of the microphone.
const SILENT: f32 = 0.012;

/// Models that run here and can be downloaded. Both know many languages.
struct Offered {
    id: &'static str,
    name: &'static str,
    detail: &'static str,
    file: &'static str,
    address: &'static str,
    size: u64,
    sha256: &'static str,
}

const OFFERED: [Offered; 2] = [
    Offered {
        id: "qwen3-asr",
        name: "Qwen3-ASR",
        detail: "30 languages, and good when they are mixed",
        file: "Qwen3-ASR-0.6B-Q8_0.gguf",
        address: "/handy-computer/Qwen3-ASR-0.6B-gguf/resolve/main/Qwen3-ASR-0.6B-Q8_0.gguf",
        size: 850_423_456,
        sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
    },
    Offered {
        id: "whisper-turbo",
        name: "Whisper Turbo",
        detail: "99 languages, one at a time",
        file: "whisper-large-v3-turbo-Q5_K_M.gguf",
        address: "/handy-computer/whisper-large-v3-turbo-gguf/resolve/main/whisper-large-v3-turbo-Q5_K_M.gguf",
        size: 619_628_096,
        sha256: "06fc9923c09fb3ae878ea12c34d1be3ed18fad039ab14b4b045c7b6c40af56b2",
    },
];

/// Where other apps keep theirs, below the home folder.
const PLACES: &[&str] = &[
    ".whisper-cpp-models",
    ".cache/whisper.cpp",
    "whisper.cpp/models",
    "superwhisper",
    "Library/Application Support/com.pais.handy/models",
    "Library/Application Support/com.prakashjoshipax.VoiceInk/WhisperModels",
    "Library/Application Support/MacWhisper/models",
    ".local/share/com.pais.handy/models",
    "AppData/Roaming/com.pais.handy/models",
];

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    model: Option<String>,
    /// Leaves out what was not meant to be written. Only Google's can.
    tidy: bool,
    /// Names and the like that the user wants spelled this way, in every project.
    #[serde(default)]
    words: Vec<String>,
    /// For Google.
    key: Option<String>,
    /// The one that was not chosen by the user, and that they know of.
    told: Option<String>,
}

#[derive(Default)]
struct State {
    settings: Settings,
    /// Bytes that are there of what is being downloaded.
    downloading: HashMap<&'static str, u64>,
    /// What OpenRouter offers, once it was asked.
    routed: Option<(&'static str, &'static str)>,
}

/// Cheap to clone; all of them are the same.
#[derive(Clone)]
pub struct Speech {
    folder: PathBuf,
    hub: Hub,
    ears: Ears,
    state: Arc<Mutex<State>>,
}

/// Something that was found on this computer.
struct Found {
    path: PathBuf,
    name: String,
    place: String,
    is_english: bool,
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_default()
}

fn from_env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// Where a service is, or where a test says it is.
fn address(variable: &str, usual: &str) -> String {
    from_env(variable).unwrap_or_else(|| usual.to_owned())
}

fn read_json(path: &Path) -> Value {
    std::fs::read(path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
}

/// The key pi has for a provider. Signing in to OpenRouter gives a key as well;
/// with any other it is a session of pi's, which is not for us to use.
fn key_of_pi(provider: &str) -> Option<String> {
    let known = &read_json(&home().join(".pi/agent/auth.json"))[provider];
    let of_session = known["access"].as_str().filter(|_| provider == "openrouter");
    known["key"].as_str().or(of_session).filter(|key| !key.is_empty()).map(str::to_owned)
}

fn key_of_openrouter() -> Option<String> {
    from_env("OPENROUTER_API_KEY").or_else(|| key_of_pi("openrouter"))
}

/// One for Google that is already here.
fn key_of_google() -> Option<String> {
    let of_cli = || {
        let file = std::fs::read_to_string(home().join(".gemini/.env")).ok()?;
        let line = file.lines().find_map(|line| line.trim().strip_prefix("GEMINI_API_KEY="))?;
        Some(line.trim_matches(['"', '\'', ' ']).to_owned()).filter(|key| !key.is_empty())
    };
    from_env("GEMINI_API_KEY").or_else(|| from_env("GOOGLE_API_KEY")).or_else(|| key_of_pi("google")).or_else(of_cli)
}

fn found() -> Vec<Found> {
    let places = PLACES.iter().map(|place| home().join(place));
    let mut found = Vec::new();
    for place in places.chain([PathBuf::from("/opt/homebrew/share/whisper-cpp")]) {
        for entry in std::fs::read_dir(&place).into_iter().flatten().flatten() {
            let (path, file) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            let large = entry.metadata().is_ok_and(|info| info.is_file() && info.len() > 20 << 20);
            let Some(name) = name_of(&file).filter(|_| large) else { continue };
            // The app it belongs to, or else the folder.
            let place = place.to_string_lossy();
            let apps = [
                ("handy", "Handy"),
                ("VoiceInk", "VoiceInk"),
                ("MacWhisper", "MacWhisper"),
                ("superwhisper", "superwhisper"),
            ];
            let app = apps.iter().find(|(part, _)| place.contains(part)).map(|(_, app)| (*app).to_owned());
            let place = app.unwrap_or_else(|| place.replacen(&*home().to_string_lossy(), "~", 1));
            found.push(Found { path, name, place, is_english: file.contains(".en") });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found.dedup_by(|a, b| a.name == b.name);
    found
}

/// `ggml-large-v3-turbo-q5_0.bin` is Whisper large-v3-turbo. None if it is no such model.
fn name_of(file: &str) -> Option<String> {
    let stem = file.strip_suffix(".bin").or_else(|| file.strip_suffix(".gguf"))?;
    let lower = stem.to_lowercase();
    if ["silero", "vad", "encoder", "diar"].iter().any(|other| lower.contains(other)) {
        return None;
    }
    let plain = |name: &str| {
        let cut = name.to_lowercase().find("-q").filter(|at| name[at + 2..].starts_with(|c: char| c.is_ascii_digit()));
        name[..cut.unwrap_or(name.len())].to_owned()
    };
    if let Some(size) = stem.strip_prefix("ggml-") {
        let sizes = ["tiny", "base", "small", "medium", "large"];
        return sizes.iter().any(|known| size.starts_with(known)).then(|| format!("Whisper {}", plain(size)));
    }
    let known = ["whisper", "qwen3-asr", "parakeet", "sensevoice", "canary", "moonshine", "cohere-transcribe"];
    known.iter().any(|known| lower.starts_with(known)).then(|| plain(stem))
}

pub fn http() -> Result<&'static reqwest::Client> {
    static HTTP: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    let http = HTTP.get_or_init(|| {
        #[allow(deprecated)] // iroh uses the same one.
        rustls::crypto::ring::default_provider().install_default().ok();
        reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).build().ok()
    });
    http.as_ref().context("no HTTP here")
}

impl Speech {
    pub fn load(folder: &Path, hub: Hub) -> Self {
        let settings = serde_json::from_value(read_json(&folder.join("speech.json"))).unwrap_or_default();
        let state = Arc::new(Mutex::new(State { settings, ..State::default() }));
        let speech = Self { folder: folder.to_owned(), hub, ears: Ears::default(), state };
        // The first time after an update takes ten seconds, which nobody should wait
        // for who has just spoken.
        let early = speech.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            // One that nobody has used yet may never be.
            let is_used = early.lock().settings.model.is_some() || early.lock().settings.told.is_some();
            if is_used
                && let Ok(Some(path)) = early.local(&early.in_use().await)
                && early.ears.warm(&path).await.is_ok()
            {
                early.ears.close_unless_used();
            }
        });
        speech
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Settings)) {
        let mut state = self.lock();
        change(&mut state.settings);
        let body = serde_json::to_vec_pretty(&state.settings).unwrap_or_default();
        if let Err(error) = write_private(&self.folder.join("speech.json"), &body) {
            log!("could not save the settings of dictation: {error}");
        }
    }

    fn file_of(&self, offered: &Offered) -> PathBuf {
        self.folder.join("speech").join(offered.file)
    }

    /// Looks at files, so it is for a thread of its own.
    fn wire(&self) -> Value {
        let (settings, downloading, routed) = {
            let state = self.lock();
            (state.settings.clone(), state.downloading.clone(), state.routed)
        };
        let own_key = settings.key.is_some();
        let mut models = vec![json!({
            "id": "gemini", "name": "Gemini Transcribe 1", "place": "Google", "recommended": true,
            "detail": "93 languages, also mixed. Free to try, then about $0.19 an hour",
            "state": if own_key || key_of_google().is_some() { "ready" } else { "key" }, "ownKey": own_key,
        })];
        if let Some((_, name)) = routed.filter(|_| key_of_openrouter().is_some()) {
            models.push(json!({"id": "openrouter", "name": name, "place": "OpenRouter", "state": "ready",
                "detail": "The sign-in of pi. About $0.20 an hour"}));
        }
        for offered in &OFFERED {
            let state = match downloading.get(offered.id) {
                Some(_) => "loading",
                None if self.file_of(offered).is_file() => "ready",
                None => "absent",
            };
            models.push(json!({"id": offered.id, "name": offered.name, "place": "This computer", "state": state,
                "detail": offered.detail, "size": offered.size, "done": downloading.get(offered.id)}));
        }
        for found in found() {
            let languages = if found.is_english { "English only" } else { "Many languages" };
            models.push(json!({"id": format!("file:{}", found.path.display()), "name": found.name,
                "place": "This computer", "state": "ready", "found": true,
                "detail": format!("{languages}. Found in {}", found.place)}));
        }
        let is_there = |id: &String| models.iter().any(|model| model["id"] == **id && model["state"] == "ready");
        let (chosen, news) = match settings.model.filter(is_there) {
            Some(chosen) => (Some(chosen), None),
            None => {
                let best = best(&models);
                let id = best.and_then(|model| model["id"].as_str()).map(str::to_owned);
                (id.clone(), best.filter(|_| id != settings.told).map(introduction))
            }
        };
        json!({"type": "speech", "model": chosen, "news": news, "words": settings.words, "tidy": settings.tidy, "models": models})
    }

    /// The model in use, chosen or not.
    async fn in_use(&self) -> String {
        self.ask_openrouter().await;
        let speech = self.clone();
        let wire = tokio::task::spawn_blocking(move || speech.wire()).await.unwrap_or_default();
        wire["model"].as_str().unwrap_or_default().to_owned()
    }

    fn tell(&self) {
        let speech = self.clone();
        tokio::task::spawn_blocking(move || speech.hub.send(Msg::Tell(speech.wire())));
    }

    /// Everything but `transcribe`. What goes wrong is said to who asked.
    pub async fn command(self, conn: u64, command: Value) {
        let text = |key: &str| command[key].as_str().unwrap_or_default().trim().to_owned();
        let done = match command["type"].as_str().unwrap_or_default() {
            "speech" => {
                self.ask_openrouter().await;
                let speech = self.clone();
                let frame = tokio::task::spawn_blocking(move || speech.wire()).await.unwrap_or_default();
                return self.hub.send(Msg::Reply { conn, frame });
            }
            "speech_set" => self.set(&command).await,
            "speech_download" => self.download(&text("model")).await,
            "speech_stop" => {
                self.lock().downloading.retain(|id, _| *id != text("model"));
                Ok(())
            }
            "speech_remove" => self.remove(&text("model")),
            // Someone starts to speak, and the model can be there when they are done.
            "speech_warm" => {
                if let Ok(Some(path)) = self.local(&self.in_use().await) {
                    self.ears.warm(&path).await.ok();
                }
                return;
            }
            _ => return,
        };
        if let Err(error) = done {
            let frame = json!({"type": "error", "cmd": command["type"], "message": format!("{error:#}")});
            self.hub.send(Msg::Reply { conn, frame });
        }
        self.tell();
    }

    async fn set(&self, command: &Value) -> Result<()> {
        if let Some(key) = command["key"].as_str().map(str::trim) {
            if !key.is_empty() {
                check_key(key).await?;
            }
            self.change(|settings| settings.key = Some(key.to_owned()).filter(|key| !key.is_empty()));
        }
        if let Some(told) = command["told"].as_str() {
            self.change(|settings| settings.told = Some(told.to_owned()));
        }
        if let Some(tidy) = command["tidy"].as_bool() {
            self.change(|settings| settings.tidy = tidy);
        }
        if let Some(words) = command["words"].as_str() {
            let words = own_words(words);
            self.change(|settings| settings.words = words);
        }
        if let Some(model) = command["model"].as_str() {
            self.change(|settings| settings.model = Some(model.to_owned()).filter(|model| !model.is_empty()));
        }
        Ok(())
    }

    /// Which of Google's models it has, which changes. Asked once.
    async fn ask_openrouter(&self) {
        if self.lock().routed.is_some() || key_of_openrouter().is_none() {
            return;
        }
        let Ok(http) = http() else { return };
        let address = format!("{}/audio/transcriptions/models", openrouter());
        let asked = async { http.get(address).timeout(Duration::from_secs(6)).send().await?.json::<Value>().await };
        let Ok(answer) = asked.await else { return };
        let has = |id: &str| answer["data"].as_array().is_some_and(|all| all.iter().any(|model| model["id"] == *id));
        self.lock().routed = ROUTED.into_iter().find(|(id, _)| has(id));
    }

    async fn download(&self, id: &str) -> Result<()> {
        let offered = OFFERED.iter().find(|offered| offered.id == id).context("there is no such model")?;
        let (target, partial) = (self.file_of(offered), self.file_of(offered).with_extension("part"));
        if target.is_file() || self.lock().downloading.contains_key(offered.id) {
            return Ok(());
        }
        std::fs::create_dir_all(self.folder.join("speech"))?;
        // Goes on where it was interrupted.
        let there = partial.metadata().map_or(0, |info| info.len()).min(offered.size);
        self.lock().downloading.insert(offered.id, there);
        self.tell();
        let done = self.fetch(offered, &partial, there).await;
        let wanted = self.lock().downloading.remove(offered.id).is_some();
        if !wanted {
            std::fs::remove_file(&partial).ok();
            return Ok(());
        }
        done.with_context(|| format!("Could not download {}", offered.name))?;
        std::fs::rename(&partial, &target)?;
        log!("downloaded {}", offered.file);
        // Whoever downloads the first one wants to use it.
        if self.lock().settings.model.is_none() {
            self.change(|settings| settings.model = Some(offered.id.into()));
        }
        Ok(())
    }

    async fn fetch(&self, offered: &'static Offered, partial: &Path, mut there: u64) -> Result<()> {
        use std::io::Write as _;
        let address = address("TIVE_MODELS_URL", "https://huggingface.co") + offered.address;
        let mut asked = http()?.get(address);
        if there > 0 {
            asked = asked.header("Range", format!("bytes={there}-"));
        }
        let mut answer = asked.send().await?.error_for_status()?;
        let goes_on = answer.status().as_u16() == 206;
        there = if goes_on { there } else { 0 };
        let mut file =
            std::fs::OpenOptions::new().create(true).append(goes_on).write(true).truncate(!goes_on).open(partial)?;
        let mut told = Instant::now();
        while let Some(piece) = tokio::time::timeout(Duration::from_secs(60), answer.chunk()).await?? {
            file.write_all(&piece)?;
            there += piece.len() as u64;
            match self.lock().downloading.get_mut(offered.id) {
                Some(done) => *done = there,
                None => return Ok(()),
            }
            if told.elapsed() > Duration::from_millis(400) {
                told = Instant::now();
                self.tell();
            }
        }
        file.flush()?;
        drop(file);
        let partial = partial.to_owned();
        let is_whole = tokio::task::spawn_blocking(move || -> Result<bool> {
            let mut hash = sha2::Sha256::new();
            std::io::copy(&mut std::fs::File::open(&partial)?, &mut hash)?;
            let sum: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
            if sum != offered.sha256 {
                std::fs::remove_file(&partial)?;
            }
            Ok(sum == offered.sha256)
        });
        ensure!(is_whole.await??, "it arrived damaged; try again");
        Ok(())
    }

    fn remove(&self, id: &str) -> Result<()> {
        let offered = OFFERED.iter().find(|offered| offered.id == id).context("it belongs to another app")?;
        self.ears.close();
        std::fs::remove_file(self.file_of(offered))?;
        if self.lock().settings.model.as_deref() == Some(id) {
            self.change(|settings| settings.model = None);
        }
        Ok(())
    }

    /// The file of a model that runs here. None for one that runs elsewhere.
    fn local(&self, id: &str) -> Result<Option<PathBuf>> {
        if let Some(path) = id.strip_prefix("file:") {
            // Only what was offered: an app could name any file.
            let known = found().into_iter().find(|found| found.path == Path::new(path));
            return Ok(Some(known.context("The model is not there any more")?.path));
        }
        let offered = OFFERED.iter().find(|offered| offered.id == id).map(|offered| self.file_of(offered));
        ensure!(offered.as_ref().is_none_or(|path| path.is_file()), "The model is not downloaded");
        Ok(offered)
    }

    /// What was said, or why it is not known.
    pub async fn transcribe(&self, command: &Value, project: Option<(PathBuf, bool)>) -> Result<String> {
        let audio = BASE64_STANDARD.decode(command["data"].as_str().unwrap_or_default())?;
        let kind = command["mime"].as_str().unwrap_or_default().to_owned();
        // One device may have another one, such as a phone that is spoken to outside.
        let own = command["model"].as_str().filter(|own| !own.is_empty()).map(str::to_owned);
        let model = match own {
            Some(own) => own,
            None => self.in_use().await,
        };
        ensure!(!model.is_empty(), "Choose in the settings how Tive should listen");
        let words = tokio::task::spawn_blocking(move || project.map(|(folder, trusted)| words_of(&folder, trusted)));
        let mut own = self.lock().settings.words.clone();
        own.extend(words.await?.unwrap_or_default());
        own.dedup();
        // Those of the user come first, so they are never the ones left out.
        own.truncate(MOST_WORDS);
        let words = own;
        let (audio, samples) = tokio::task::spawn_blocking(move || {
            let samples = crate::ears::samples(&audio, &kind);
            (audio, samples)
        })
        .await?;
        let samples = samples.context("The recording cannot be read")?;
        let loudest = samples.iter().fold(0_f32, |most, sample| most.max(sample.abs()));
        ensure!(samples.len() > 1600 && loudest > SILENT, "Nothing was heard. Is the microphone on?");
        let is_wav = audio.starts_with(b"RIFF");
        let text = match &*model {
            "gemini" => self.ask_gemini(&audio, is_wav, &words).await?,
            "openrouter" => self.ask_routed(&audio, is_wav, &words).await?,
            _ => {
                let path = self.local(&model)?.context("Choose in the settings how Tive should listen")?;
                self.ears.hear(&path, &samples, &words).await?
            }
        };
        let text = text.trim();
        ensure!(!text.is_empty(), "Nothing was understood");
        Ok(text.to_owned())
    }

    async fn ask_gemini(&self, audio: &[u8], is_wav: bool, words: &[String]) -> Result<String> {
        let (key, tidy) = {
            let state = self.lock();
            (state.settings.key.clone(), state.settings.tidy)
        };
        let key = key.or_else(key_of_google).context("Google needs a key, in the settings")?;
        let kind = if is_wav { "audio/wav" } else { "audio/m4a" };
        let body = json!({
            "model": GEMINI,
            // Google would keep the recording otherwise.
            "store": false,
            "input": [{"type": "audio", "data": BASE64_STANDARD.encode(audio), "mime_type": kind}],
            "generation_config": {"transcription_config": {
                "custom_vocabulary": words,
                "mode": if tidy { "smart" } else { "verbatim" },
            }},
        });
        let asked = http()?.post(format!("{}/interactions", google())).header("x-goog-api-key", key);
        let answer = said(asked.json(&body), "Google").await?;
        let steps = answer["steps"].as_array().into_iter().flatten();
        let parts = steps.filter_map(|step| step["content"].as_array()).flatten();
        Ok(parts.filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join(""))
    }

    async fn ask_routed(&self, audio: &[u8], is_wav: bool, words: &[String]) -> Result<String> {
        self.ask_openrouter().await;
        let model = self.lock().routed.context("OpenRouter does not have the model now")?.0;
        let key = key_of_openrouter().context("Sign in to OpenRouter in pi first")?;
        let format = if is_wav { "wav" } else { "m4a" };
        let body = json!({"model": model, "keyterms": words,
            "input_audio": {"data": BASE64_STANDARD.encode(audio), "format": format}});
        let asked = http()?.post(format!("{}/audio/transcriptions", openrouter())).bearer_auth(key);
        let answer = said(asked.json(&body), "OpenRouter").await?;
        Ok(answer["text"].as_str().unwrap_or_default().to_owned())
    }
}

fn google() -> String {
    address("TIVE_GOOGLE_URL", "https://generativelanguage.googleapis.com/v1beta")
}

fn openrouter() -> String {
    address("TIVE_OPENROUTER_URL", "https://openrouter.ai/api/v1")
}

/// The answer to a question, or what is wrong in words of whoever was asked.
async fn said(asked: reqwest::RequestBuilder, who: &str) -> Result<Value> {
    let answer = asked.timeout(PATIENCE).send().await;
    let answer = answer.map_err(|error| match error.is_timeout() {
        true => anyhow!("{who} took too long"),
        false => anyhow!("{who} cannot be reached"),
    })?;
    let status = answer.status();
    let body: Value = answer.json().await.unwrap_or_default();
    if status.is_success() {
        return Ok(body);
    }
    // Google wraps some of its errors in a list.
    let problem = body.get("error").or_else(|| body[0].get("error")).cloned().unwrap_or_default();
    let why = problem["message"].as_str().unwrap_or("something went wrong there");
    match status.as_u16() {
        401 | 403 => bail!("{who} does not accept the key: {why}"),
        429 => bail!("{who} says you are over your limit for now"),
        _ => bail!("{who}: {why}"),
    }
}

async fn check_key(key: &str) -> Result<()> {
    let asked = http()?.get(format!("{}/models/{GEMINI}", google())).header("x-goog-api-key", key);
    said(asked, "Google").await.map(drop)
}

/// Which of those that are ready listens until the user chooses. What stays here
/// goes first if it is good, and what knows only English goes last.
fn best(models: &[Value]) -> Option<&Value> {
    let rank = |model: &Value| {
        let text = |key: &str| model[key].as_str().unwrap_or_default().to_lowercase();
        let (id, name) = (text("id"), text("name"));
        let is_good =
            ["large", "turbo", "qwen3-asr", "parakeet", "canary", "cohere"].iter().any(|it| name.contains(it));
        match &*id {
            "gemini" => 2,
            "openrouter" => 3,
            _ if text("detail").starts_with("english") => 5,
            _ if OFFERED.iter().any(|offered| offered.id == id) => 0,
            _ if is_good => 1,
            _ => 4,
        }
    };
    models.iter().filter(|model| model["state"] == "ready").min_by_key(|model| rank(model))
}

/// Said the first time someone speaks to a model that they did not choose.
fn introduction(model: &Value) -> String {
    let name = model["name"].as_str().unwrap_or_default();
    let how = match model["id"].as_str().unwrap_or_default() {
        "gemini" => "with the Google key found on your computer. What you say goes to Google",
        "openrouter" => "through your OpenRouter sign-in. What you say goes to Google, paid from your balance there",
        _ if model["detail"].as_str().is_some_and(|detail| detail.starts_with("English")) => {
            "found on your computer. It only knows English"
        }
        _ => "on your computer. What you say stays there",
    };
    format!("Dictating with {name}, {how}. You can change this in Settings")
}

/// What the user typed, with commas or lines between them.
fn own_words(typed: &str) -> Vec<String> {
    let words = typed.split([',', '\n', ';']).map(|word| word.split_whitespace().collect::<Vec<_>>().join(" "));
    let mut all: Vec<String> = Vec::new();
    for word in words.filter(|word| !word.is_empty() && word.chars().count() <= 60) {
        if !all.contains(&word) {
            all.push(word);
        }
    }
    all.truncate(MOST_WORDS / 2);
    all
}

/// Names in a project that are spelled in a way of their own.
fn words_of(folder: &Path, trusted: bool) -> Vec<String> {
    let mut files = crate::files::all(folder, trusted);
    files.sort_by_key(|path| (path.matches('/').count(), path.len()));
    let project = folder.file_name().map(|name| name.to_string_lossy().into_owned());
    words_in(project.into_iter().chain(["GitHub".into(), "README.md".into()]), &files)
}

fn words_in(first: impl Iterator<Item = String>, files: &[String]) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let names = files.iter().filter_map(|path| path.rsplit('/').next()).map(str::to_owned);
    for word in first.chain(names) {
        let fits = (3..=40).contains(&word.len()) && !word.starts_with('.') && word.is_ascii();
        if fits && !words.contains(&word) {
            words.push(word);
        }
        if words.len() == MOST_WORDS {
            break;
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_of_other_apps_have_names() {
        assert_eq!(name_of("ggml-base.en.bin").as_deref(), Some("Whisper base.en"));
        assert_eq!(name_of("ggml-large-v3-turbo-q5_0.bin").as_deref(), Some("Whisper large-v3-turbo"));
        assert_eq!(name_of("parakeet-tdt-0.6b-v3-Q8_0.gguf").as_deref(), Some("parakeet-tdt-0.6b-v3"));
        for other in
            ["ggml-silero-v5.1.2.bin", "ggml-base-encoder.bin", "llama-3-8b.gguf", "notes.txt", "ggml-model.bin"]
        {
            assert_eq!(name_of(other), None, "{other}");
        }
    }

    #[test]
    fn the_best_of_what_is_here_listens() {
        let model = |id: &str, name: &str, detail: &str, state: &str| json!({"id": id, "name": name, "detail": detail, "state": state});
        let mut models = vec![
            model("gemini", "Gemini Transcribe 1", "93 languages", "key"),
            model("qwen3-asr", "Qwen3-ASR", "30 languages", "absent"),
            model("file:/a", "Whisper base.en", "English only. Found in ~/a", "ready"),
        ];
        let chosen = |models: &[Value]| best(models).map(|model| model["id"].as_str().unwrap().to_owned());
        assert_eq!(chosen(&models[..2]), None);
        assert_eq!(chosen(&models).as_deref(), Some("file:/a"));
        assert!(introduction(&models[2]).contains("only knows English"));
        for (id, name) in [("file:/b", "Whisper small"), ("openrouter", "Gemini"), ("file:/c", "Whisper large-v3")] {
            models.push(model(id, name, "Many languages", "ready"));
            assert_eq!(chosen(&models).as_deref(), Some(id));
        }
        models[1]["state"] = "ready".into();
        assert_eq!(chosen(&models).as_deref(), Some("qwen3-asr"));
    }

    #[test]
    fn words_of_the_user_are_kept_as_they_typed_them() {
        assert_eq!(own_words(" Kubernetes,Jürgen  Groß,, Kubernetes\nTive "), ["Kubernetes", "Jürgen Groß", "Tive"]);
        assert!(own_words(&"a, ".repeat(3)).len() == 1 && own_words(&"x".repeat(61)).is_empty());
    }

    #[test]
    fn names_of_a_project_are_told_once_and_not_too_many() {
        let files: Vec<_> =
            ["src/main.rs", "web/main.rs", ".env", "docs/ARCHITECTURE.md", "a", "中文.md"].map(String::from).into();
        assert_eq!(words_in(["tive".to_owned()].into_iter(), &files), ["tive", "main.rs", "ARCHITECTURE.md"]);
        let many: Vec<_> = (0..500).map(|n| format!("file{n}.rs")).collect();
        assert_eq!(words_in(std::iter::empty(), &many).len(), MOST_WORDS);
    }
}
