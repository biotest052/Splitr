use gpui::{AppContext, Context, Entity, FocusHandle, PathPromptOptions, PromptLevel, Window};
use splitr_core::{
    audio::{self, AudioInfo, Waveform},
    history::{self, Outcome, Queued, Record},
    models::{self, InstallProgress, Model},
    separation::{self, Separated, Stage},
    settings::{Format, ModelMode, Preset, Settings, Stems},
    tools,
    worker::{self, SetupStage},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    runtime::Handle,
    sync::{Semaphore, mpsc, oneshot},
};

use crate::{
    input::{Changed, TextInput},
    player::{self, Engine, Player, Track},
    widgets::set_light,
};

/// Most audio files taken from one drop or folder.
const MOST_FILES: usize = 200;
/// Most lanes in the mixer, so memory stays reasonable.
const MOST_LANES: usize = 10;
const PREVIEW_SECONDS: f64 = 30.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Separate,
    Jobs,
    Settings,
    Listen,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum JobFilter {
    Queue,
    Completed,
    Failed,
}

impl JobFilter {
    pub fn includes(self, status: &JobStatus) -> bool {
        match self {
            Self::Queue => matches!(status, JobStatus::Queued | JobStatus::Running(_)),
            Self::Completed => matches!(status, JobStatus::Completed(_)),
            Self::Failed => matches!(status, JobStatus::Failed(_) | JobStatus::Cancelled),
        }
    }
}

pub enum InputStatus {
    Inspecting,
    Ready(AudioInfo),
    Invalid(String),
}

pub struct Input {
    pub id: u64,
    pub path: PathBuf,
    pub status: InputStatus,
}

#[derive(Clone)]
pub enum JobStatus {
    Queued,
    Running(Stage),
    Completed(Vec<PathBuf>),
    Failed(String),
    Cancelled,
}

pub struct Job {
    pub id: u64,
    pub input: PathBuf,
    pub models: Vec<Model>,
    pub settings: Settings,
    pub status: JobStatus,
    pub cancel: Option<oneshot::Sender<()>>,
    pub cancel_requested: bool,
    /// A short excerpt that is not kept in history.
    pub preview: bool,
    history_id: Option<i64>,
    pub labels: Vec<String>,
    pub started: Option<Instant>,
    pub took: Option<f64>,
    pub audio_seconds: Option<f64>,
    pub peak_memory: Option<u64>,
    /// Which model of an ensemble is running.
    pub model_index: usize,
}

impl Job {
    fn new(id: u64, input: PathBuf, models: Vec<Model>, settings: Settings) -> Self {
        Self {
            id,
            input,
            models,
            settings,
            status: JobStatus::Queued,
            cancel: None,
            cancel_requested: false,
            preview: false,
            history_id: None,
            labels: Vec::new(),
            started: None,
            took: None,
            audio_seconds: None,
            peak_memory: None,
            model_index: 0,
        }
    }

    pub fn model_name(&self) -> String {
        self.models
            .iter()
            .map(|model| model.name.as_str())
            .collect::<Vec<_>>()
            .join(" + ")
    }

    /// Stem name of a completed file.
    pub fn label(&self, index: usize, path: &Path) -> String {
        self.labels.get(index).cloned().unwrap_or_else(|| {
            path.file_stem()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
        })
    }

    fn finished(&self) -> bool {
        !matches!(self.status, JobStatus::Queued | JobStatus::Running(_))
    }
}

#[derive(Clone)]
pub enum WaveState {
    Loading,
    Ready(Arc<Waveform>),
    Unavailable,
}

pub struct Installing {
    pub id: String,
    pub bytes: u64,
    pub verifying: bool,
}

/// What is being dragged with the pointer.
#[derive(Clone, PartialEq, Eq)]
pub enum Drag {
    /// Scrubbing through a file.
    Scrub(PathBuf),
    /// Selecting a loop, from this many milliseconds.
    Loop(PathBuf, u64),
    Volume(usize),
}

enum Update {
    Length(f64),
    Stage(Stage),
}

pub struct Desktop {
    pub page: Page,
    pub settings: Settings,
    pub inputs: Vec<Input>,
    pub catalog: Vec<Model>,
    pub installed: Vec<String>,
    pub jobs: Vec<Job>,
    pub job_filter: JobFilter,
    /// Jobs restored from the last session wait until resumed.
    pub paused: bool,
    pub installing: Option<Installing>,
    pub download_abort: Option<tokio::task::AbortHandle>,
    pub worker_ready: bool,
    pub setup_stage: Option<SetupStage>,
    pub setup_error: Option<String>,
    pub checking_installation: bool,
    pub setup_complete: bool,
    pub setup_steps_done: u8,
    pub featured_job: Option<u64>,
    /// The dropdown that is open, and when one was last closed by a click elsewhere.
    pub open_menu: Option<&'static str>,
    pub menu_dismissed: Option<(&'static str, Instant)>,
    pub sample_mode: bool,
    pub show_more: bool,
    setup_abort: Option<tokio::task::AbortHandle>,
    pub notice: Option<String>,
    pub toast: Option<(&'static str, Instant)>,
    pub player: Option<Player>,
    pub drag: Option<Drag>,
    pub waves: HashMap<PathBuf, WaveState>,
    pub search: Entity<TextInput>,
    pub template: Entity<TextInput>,
    pub focus: FocusHandle,
    decoders: Arc<Semaphore>,
    quitting: bool,
    runtime: Handle,
    serial: u64,
}

impl Desktop {
    pub fn new(runtime: Handle, cx: &mut Context<Self>) -> Self {
        let mut notice = None;
        let settings = Settings::load().unwrap_or_else(|error| {
            notice = Some(format!("Settings could not be loaded. {error}"));
            Settings::default()
        });
        set_light(settings.light_theme);
        let catalog = models::catalog().unwrap_or_else(|error| {
            notice = Some(format!("The model library could not be loaded. {error}"));
            Vec::new()
        });
        // Previews from earlier sessions are throwaway.
        if let Some(previews) = preview_directory() {
            let _ = std::fs::remove_dir_all(previews);
        }
        let checks = catalog.clone();
        let verified = runtime.spawn_blocking(move || {
            checks
                .into_iter()
                .filter(|model| model.verify_installation().is_ok())
                .map(|model| model.id)
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |entity, cx| {
            let installed = verified.await.unwrap_or_default();
            let _ = entity.update(cx, |this, cx| {
                this.checking_installation = false;
                for id in installed {
                    if !this.installed.contains(&id) {
                        this.installed.push(id);
                    }
                }
                this.choose_installed_model();
                cx.notify();
            });
        })
        .detach();
        if tools::find("sqlite3").is_some() {
            Self::load_history(&runtime, cx);
        }
        let search = cx.new(|cx| TextInput::new(String::new(), "Search by file or model", cx));
        cx.subscribe(&search, |_, _, _: &Changed, cx| cx.notify())
            .detach();
        let template = cx.new(|cx| TextInput::new(settings.template.clone(), "{stem}", cx));
        cx.subscribe(&template, |this, template, _: &Changed, cx| {
            this.settings.template = template.read(cx).text.clone();
            this.save_settings(cx);
        })
        .detach();
        let mut desktop = Self {
            page: Page::Separate,
            settings,
            inputs: Vec::new(),
            catalog,
            installed: Vec::new(),
            jobs: Vec::new(),
            job_filter: JobFilter::Queue,
            paused: false,
            installing: None,
            download_abort: None,
            worker_ready: worker::is_ready(),
            setup_stage: None,
            setup_error: None,
            checking_installation: true,
            setup_complete: false,
            setup_steps_done: 0,
            featured_job: None,
            open_menu: None,
            menu_dismissed: None,
            sample_mode: false,
            show_more: false,
            setup_abort: None,
            notice,
            toast: None,
            player: None,
            drag: None,
            waves: HashMap::new(),
            search,
            template,
            focus: cx.focus_handle(),
            decoders: Arc::new(Semaphore::new(2)),
            quitting: false,
            runtime,
            serial: 0,
        };
        desktop.restore_queue();
        desktop
    }

    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn show_toast(&mut self, message: &'static str, cx: &mut Context<Self>) {
        let shown_at = Instant::now();
        self.toast = Some((message, shown_at));
        let delay = cx.background_executor().timer(Duration::from_secs(3));
        cx.spawn(async move |entity, cx| {
            delay.await;
            let _ = entity.update(cx, |this, cx| {
                if this.toast.is_some_and(|(_, at)| at == shown_at) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn copy_with_feedback(
        &mut self,
        text: String,
        confirmation: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.show_toast(confirmation, cx);
    }

    /// Asks a yes/no question and runs `then` only on yes.
    fn confirm(
        window: &mut Window,
        cx: &mut Context<Self>,
        question: &str,
        detail: &str,
        yes: &'static str,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let answer = window.prompt(
            PromptLevel::Warning,
            question,
            Some(detail),
            &["Cancel", yes],
            cx,
        );
        cx.spawn(async move |entity, cx| {
            if answer.await == Ok(1) {
                let _ = entity.update(cx, |this, cx| then(this, cx));
            }
        })
        .detach();
    }

    // ---- history and queue ----

    fn load_history(runtime: &Handle, cx: &mut Context<Self>) {
        let history = runtime.spawn(async { history::load(&history::database_path()?).await });
        cx.spawn(async move |entity, cx| {
            let result = history.await;
            let _ = entity.update(cx, |this, cx| {
                match result {
                    Ok(Ok(records)) => this.restore_history(records),
                    Ok(Err(error)) => {
                        this.notice = Some(format!("Could not load job history. {error}"))
                    }
                    Err(error) => this.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn find_models(&self, ids: &[String]) -> Option<Vec<Model>> {
        ids.iter()
            .map(|id| self.catalog.iter().find(|model| &model.id == id).cloned())
            .collect::<Option<Vec<_>>>()
            .filter(|models| !models.is_empty())
    }

    fn restore_history(&mut self, records: Vec<(i64, Record)>) {
        let mut restored = Vec::new();
        for (row, record) in records {
            let mut ids = vec![record.model_id.clone()];
            ids.extend(record.ensemble);
            let Some(models) = self.find_models(&ids) else {
                continue;
            };
            let id = self.next_serial();
            let mut job = Job::new(id, record.input, models, record.settings);
            job.history_id = Some(row);
            job.labels = record.labels;
            job.took = record.took_seconds;
            job.audio_seconds = record.audio_seconds;
            job.peak_memory = record.peak_memory;
            job.status = match record.outcome {
                Outcome::Completed(stems) => JobStatus::Completed(stems),
                Outcome::Failed(error) => JobStatus::Failed(error),
                Outcome::Cancelled => JobStatus::Cancelled,
            };
            restored.push(job);
        }
        restored.append(&mut self.jobs);
        self.jobs = restored;
    }

    fn restore_queue(&mut self) {
        match history::queue_path().and_then(|path| history::load_queue(&path)) {
            Ok(queue) => {
                for queued in queue {
                    if let Some(models) = self.find_models(&queued.models) {
                        let id = self.next_serial();
                        self.jobs
                            .push(Job::new(id, queued.input, models, queued.settings));
                    }
                }
                self.paused = !self.jobs.is_empty();
            }
            Err(error) => self.notice = Some(format!("Could not restore the queue. {error}")),
        }
    }

    fn save_queue(&mut self) {
        if self.quitting {
            return;
        }
        let queue: Vec<Queued> = self
            .jobs
            .iter()
            .filter(|job| !job.finished() && !job.preview && !job.cancel_requested)
            .map(|job| Queued {
                input: job.input.clone(),
                models: job.models.iter().map(|model| model.id.clone()).collect(),
                settings: job.settings.clone(),
            })
            .collect();
        if let Err(error) =
            history::queue_path().and_then(|path| history::save_queue(&path, &queue))
        {
            self.notice = Some(format!("Could not save the queue. {error}"));
        }
    }

    fn save_job(&mut self, id: u64, cx: &mut Context<Self>) {
        self.save_queue();
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        if job.preview || self.quitting {
            return;
        }
        let outcome = match &job.status {
            JobStatus::Completed(stems) => Outcome::Completed(stems.clone()),
            JobStatus::Failed(error) => Outcome::Failed(error.clone()),
            JobStatus::Cancelled => Outcome::Cancelled,
            JobStatus::Queued | JobStatus::Running(_) => return,
        };
        let record = Record {
            input: job.input.clone(),
            model_id: job.models[0].id.clone(),
            ensemble: job.models[1..].iter().map(|m| m.id.clone()).collect(),
            settings: job.settings.clone(),
            outcome,
            labels: job.labels.clone(),
            took_seconds: job.took,
            audio_seconds: job.audio_seconds,
            peak_memory: job.peak_memory,
        };
        let work = self
            .runtime
            .spawn(async move { history::append(&history::database_path()?, &record).await });
        cx.spawn(async move |entity, cx| {
            let result = work.await;
            let _ = entity.update(cx, |this, cx| match result {
                Ok(Ok(row)) => {
                    if let Some(job) = this.jobs.iter_mut().find(|job| job.id == id) {
                        job.history_id = Some(row);
                    }
                }
                Ok(Err(error)) => {
                    this.notice = Some(format!("Could not save job history. {error}"));
                    cx.notify();
                }
                Err(_) => {}
            });
        })
        .detach();
    }

    fn database_task(
        &mut self,
        work: impl std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let work = self.runtime.spawn(work);
        cx.spawn(async move |entity, cx| {
            if let Ok(Err(error)) = work.await {
                let _ = entity.update(cx, |this, cx| {
                    this.notice = Some(format!("Could not update job history. {error}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Removes a finished job from the list and from history; files stay.
    pub fn delete_job(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.jobs.iter().position(|j| j.id == id && j.finished()) else {
            return;
        };
        if let Some(row) = self.jobs.remove(index).history_id {
            self.database_task(
                async move { history::delete(&history::database_path()?, row).await },
                cx,
            );
        }
        cx.notify();
    }

    pub fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::confirm(
            window,
            cx,
            "Clear job history?",
            "Exported files are kept.",
            "Clear history",
            |this, cx| {
                this.jobs.retain(|job| !job.finished());
                this.database_task(
                    async { history::clear(&history::database_path()?).await },
                    cx,
                );
                cx.notify();
            },
        );
    }

    /// Called when the window is about to close; asks first if work is running.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let running = self
            .jobs
            .iter()
            .any(|job| matches!(job.status, JobStatus::Running(_)));
        if self.quitting || (!running && self.installing.is_none() && self.setup_stage.is_none()) {
            return true;
        }
        Self::confirm(
            window,
            cx,
            "Quit now?",
            "Unfinished jobs return next launch.",
            "Quit",
            |this, cx| {
                this.quitting = true;
                for job in &mut this.jobs {
                    if let Some(cancel) = job.cancel.take() {
                        let _ = cancel.send(());
                    }
                }
                this.cancel_setup();
                if let Some(download) = this.download_abort.take() {
                    download.abort();
                }
                // Give workers a moment to be stopped and their folders removed.
                let pause = cx.background_executor().timer(Duration::from_millis(500));
                cx.spawn(async move |_, cx| {
                    pause.await;
                    cx.update(|cx| cx.quit());
                })
                .detach();
            },
        );
        false
    }

    // ---- setup ----

    pub fn needs_setup(&self) -> bool {
        self.checking_installation
            || self.setup_complete
            || !self.worker_ready
            || self.installed.is_empty()
    }

    pub fn finish_setup(&mut self, cx: &mut Context<Self>) {
        self.setup_complete = false;
        self.page = Page::Separate;
        cx.notify();
    }

    pub fn setup_separation(&mut self, cx: &mut Context<Self>) {
        if self.checking_installation || self.setup_stage.is_some() || self.installing.is_some() {
            return;
        }
        let Some(model) = self.catalog.first().cloned() else {
            self.notice = Some("The starter model is unavailable.".into());
            cx.notify();
            return;
        };
        let load_history = tools::find("sqlite3").is_none();
        let id = model.id.clone();
        self.setup_stage = Some(SetupStage::Checking);
        self.setup_error = None;
        self.setup_steps_done = 0;
        self.notice = None;
        let (stages, mut progress) = mpsc::unbounded_channel();
        let work = self.runtime.spawn(async move {
            worker::setup_starter(&model, |stage| {
                let _ = stages.send(stage);
            })
            .await
        });
        self.setup_abort = Some(work.abort_handle());
        cx.spawn(async move |entity, cx| {
            while let Some(stage) = progress.recv().await {
                let _ = entity.update(cx, |this, cx| {
                    this.setup_stage = Some(stage);
                    this.setup_steps_done = match stage {
                        SetupStage::Checking | SetupStage::InstallingTools => 0,
                        SetupStage::InstallingPython
                        | SetupStage::InstallingGpu
                        | SetupStage::InstallingCpu => 1,
                        SetupStage::DownloadingModel(_) => 2,
                        SetupStage::VerifyingModel => 3,
                    };
                    cx.notify();
                });
            }
            let result = work.await;
            let _ = entity.update(cx, |this, cx| {
                this.setup_abort = None;
                this.setup_stage = None;
                this.worker_ready = worker::is_ready();
                if load_history && tools::find("sqlite3").is_some() {
                    Self::load_history(&this.runtime, cx);
                }
                match result {
                    Ok(Ok(())) => {
                        if !this.installed.contains(&id) {
                            this.installed.push(id);
                        }
                        this.choose_installed_model();
                        this.setup_steps_done = 4;
                        this.setup_complete = true;
                    }
                    Ok(Err(error)) => {
                        tracing::warn!(error = %format_args!("{error:#}"), "Separation setup failed");
                        this.setup_error = Some(format!("{error:#}"));
                    }
                    Err(error) if error.is_cancelled() => {
                        this.notice = Some("Setup cancelled. You can try again when ready.".into());
                    }
                    Err(error) => this.setup_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn cancel_setup(&mut self) {
        if let Some(setup) = &self.setup_abort {
            setup.abort();
        }
    }

    // ---- settings, files and models ----

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        set_light(self.settings.light_theme);
        if let Err(error) = self.settings.save() {
            self.notice = Some(format!("Could not save settings. {error}"));
        }
        cx.refresh_windows();
        cx.notify();
    }

    pub fn browse_audio(&mut self, folders: bool, cx: &mut Context<Self>) {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: Some("Add audio".into()),
        });
        cx.spawn(async move |entity, cx| {
            if let Ok(result) = response.await {
                let _ = entity.update(cx, |this, cx| match result {
                    Ok(Some(paths)) => this.add_paths(paths, cx),
                    Ok(None) => {}
                    Err(error) => {
                        this.notice = Some(format!("Could not open the file picker. {error}"));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Adds files, and the audio inside any folders.
    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if tools::find("ffprobe").is_none() {
            self.notice = Some(
                "Run first-time setup to install the audio tools, then add your files.".into(),
            );
            cx.notify();
            return;
        }
        let expanded = self
            .runtime
            .spawn_blocking(move || audio::expand(paths, MOST_FILES));
        cx.spawn(async move |entity, cx| {
            let paths = expanded.await.unwrap_or_default();
            let _ = entity.update(cx, |this, cx| {
                if paths.is_empty() {
                    this.notice = Some("No audio files were found there.".into());
                }
                for path in paths {
                    this.add_file(path, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn add_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.inputs.iter().any(|input| input.path == path) {
            return;
        }
        let id = self.next_serial();
        let probe_path = path.clone();
        self.inputs.push(Input {
            id,
            path,
            status: InputStatus::Inspecting,
        });
        let decoders = self.decoders.clone();
        let work = self.runtime.spawn(async move {
            let _permit = decoders.acquire_owned().await?;
            audio::inspect(&probe_path).await
        });
        cx.spawn(async move |entity, cx| {
            let status = match work.await {
                Ok(Ok(metadata)) => InputStatus::Ready(metadata),
                Ok(Err(error)) => InputStatus::Invalid(error.to_string()),
                Err(error) => InputStatus::Invalid(error.to_string()),
            };
            let _ = entity.update(cx, |this, cx| {
                if let Some(input) = this.inputs.iter_mut().find(|input| input.id == id) {
                    input.status = status;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn choose_output(&mut self, cx: &mut Context<Self>) {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose output folder".into()),
        });
        cx.spawn(async move |entity, cx| {
            if let Ok(result) = response.await {
                let _ = entity.update(cx, |this, cx| match result {
                    Ok(Some(paths)) => {
                        this.settings.output = paths.into_iter().next();
                        this.save_settings(cx);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        this.notice = Some(format!("Could not open the folder picker. {error}"));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Keeps the remembered model if it is installed, else picks the first.
    fn choose_installed_model(&mut self) {
        let remembered = self.settings.model.as_ref();
        if !remembered.is_some_and(|id| self.installed.contains(id)) {
            self.settings.model = self.installed.first().cloned();
        }
    }

    pub fn selected_model(&self) -> Option<&Model> {
        self.catalog.iter().find(|model| {
            self.settings.model.as_ref() == Some(&model.id) && self.installed.contains(&model.id)
        })
    }

    /// The selected model, then the others chosen for an ensemble or comparison.
    pub fn chosen_models(&self) -> Vec<Model> {
        let Some(first) = self.selected_model() else {
            return Vec::new();
        };
        let mut chosen = vec![first.clone()];
        if self.settings.mode != ModelMode::Single {
            chosen.extend(
                self.catalog
                    .iter()
                    .filter(|model| {
                        model.id != first.id
                            && self.installed.contains(&model.id)
                            && self.settings.extra_models.contains(&model.id)
                    })
                    .cloned(),
            );
        }
        chosen
    }

    pub fn select_model(&mut self, id: String, cx: &mut Context<Self>) {
        self.settings.extra_models.retain(|extra| extra != &id);
        self.settings.model = Some(id);
        // A new model starts from its own recommended settings.
        self.settings.tuning = Default::default();
        self.save_settings(cx);
    }

    pub fn toggle_extra_model(&mut self, id: String, cx: &mut Context<Self>) {
        let extra = &mut self.settings.extra_models;
        if let Some(index) = extra.iter().position(|chosen| chosen == &id) {
            extra.remove(index);
        } else {
            extra.push(id);
        }
        self.save_settings(cx);
    }

    pub fn import_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import matching ONNX checkpoint".into()),
        });
        cx.spawn(async move |entity, cx| {
            if let Ok(Ok(Some(paths))) = response.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = entity.update(cx, |this, cx| this.install(model, Some(path), cx));
            }
        })
        .detach();
    }

    pub fn install(&mut self, model: Model, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.installing.is_some() || self.setup_stage.is_some() {
            return;
        }
        let id = model.id.clone();
        self.installing = Some(Installing {
            id: id.clone(),
            bytes: 0,
            verifying: false,
        });
        self.notice = None;
        let is_download = path.is_none();
        let (reports, mut progress) = mpsc::unbounded_channel();
        let work = self.runtime.spawn(async move {
            model
                .install_with_progress(path, |report| {
                    let _ = reports.send(report);
                })
                .await
        });
        self.download_abort = is_download.then(|| work.abort_handle());
        cx.spawn(async move |entity, cx| {
            while let Some(report) = progress.recv().await {
                let _ = entity.update(cx, |this, cx| {
                    if let Some(installing) = &mut this.installing {
                        match report {
                            InstallProgress::Downloading(bytes) => installing.bytes = bytes,
                            InstallProgress::Verifying => installing.verifying = true,
                        }
                        cx.notify();
                    }
                });
            }
            let result = work.await;
            let _ = entity.update(cx, |this, cx| {
                this.installing = None;
                this.download_abort = None;
                match result {
                    Ok(Ok(())) => {
                        this.installed.push(id.clone());
                        this.select_model(id, cx);
                        this.show_toast("Model installed and verified", cx);
                    }
                    Ok(Err(error)) => {
                        this.notice = Some(format!("Model installation failed. {error:#}"))
                    }
                    Err(error) if error.is_cancelled() => {
                        this.notice = Some("Download cancelled.".into())
                    }
                    Err(error) => this.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn delete_model(&mut self, model: Model, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .jobs
            .iter()
            .any(|job| !job.finished() && job.models.iter().any(|m| m.id == model.id))
        {
            self.notice = Some("A queued job still needs this model.".into());
            cx.notify();
            return;
        }
        let question = format!("Delete {}?", model.name);
        let detail = format!("This frees {}.", crate::widgets::bytes(model.disk_size()));
        Self::confirm(window, cx, &question, &detail, "Delete", move |this, cx| {
            match model.remove() {
                Ok(()) => {
                    this.installed.retain(|id| id != &model.id);
                    this.settings.extra_models.retain(|id| id != &model.id);
                    this.choose_installed_model();
                    this.save_settings(cx);
                }
                Err(error) => this.notice = Some(format!("Could not delete the model. {error}")),
            }
            cx.notify();
        });
    }

    /// Typical speed (audio seconds per second) and peak memory measured here.
    pub fn measured(&self, id: &str, preset: Preset) -> (Option<f64>, Option<u64>) {
        let runs = self.jobs.iter().filter(|job| {
            !job.preview
                && matches!(job.status, JobStatus::Completed(_))
                && job.models.len() == 1
                && job.models[0].id == id
                && job.settings.preset == preset
        });
        let mut speeds: Vec<f64> = runs
            .clone()
            .filter_map(|job| Some(job.audio_seconds? / job.took?.max(0.1)))
            .collect();
        speeds.sort_by(f64::total_cmp);
        (
            speeds.get(speeds.len() / 2).copied(),
            runs.filter_map(|job| job.peak_memory).max(),
        )
    }

    /// Expected duration of a job from earlier runs of the same models.
    pub fn estimate(&self, job: &Job) -> Option<f64> {
        let seconds = if job.preview {
            PREVIEW_SECONDS
        } else {
            job.audio_seconds?
        };
        job.models
            .iter()
            .map(|model| Some(seconds / self.measured(&model.id, job.settings.preset).0?))
            .sum()
    }

    // ---- separation ----

    fn job_settings(&self, models: &[Model]) -> Settings {
        let mut settings = self.settings.clone();
        // "All" only exists when every model has the same extra stems.
        if settings.stems == Stems::All && !all_stems_available(models) {
            settings.stems = Stems::Both;
        }
        settings
    }

    pub fn queue_inputs(&mut self, cx: &mut Context<Self>) {
        let models = self.chosen_models();
        if self.needs_setup() || models.is_empty() {
            return;
        }
        let inputs: Vec<PathBuf> = self
            .inputs
            .iter()
            .filter(|input| matches!(input.status, InputStatus::Ready(_)))
            .map(|input| input.path.clone())
            .collect();
        if inputs.is_empty() {
            return;
        }
        self.inputs
            .retain(|input| !matches!(input.status, InputStatus::Ready(_)));
        let groups: Vec<Vec<Model>> = if self.settings.mode == ModelMode::Compare {
            models.into_iter().map(|model| vec![model]).collect()
        } else {
            vec![models]
        };
        for input in inputs {
            for models in &groups {
                let id = self.next_serial();
                let settings = self.job_settings(models);
                self.jobs
                    .push(Job::new(id, input.clone(), models.clone(), settings));
            }
        }
        self.paused = false;
        self.save_queue();
        self.start_next(cx);
    }

    /// Separates 30 seconds of the first file to a throwaway folder.
    pub fn preview_excerpt(&mut self, cx: &mut Context<Self>) {
        let models = self.chosen_models();
        let input = self
            .inputs
            .iter()
            .find(|input| matches!(input.status, InputStatus::Ready(_)));
        let (Some(input), Some(folder)) = (input, preview_directory()) else {
            return;
        };
        if self.needs_setup() || models.is_empty() {
            return;
        }
        let input = input.path.clone();
        let mut settings = self.job_settings(&models);
        settings.output = Some(folder);
        settings.format = Format::Wav;
        settings.template = "{stem}".into();
        let id = self.next_serial();
        let mut job = Job::new(id, input, models, settings);
        job.preview = true;
        // Ahead of the queue, since someone is waiting to hear it.
        let at = self
            .jobs
            .iter()
            .position(|job| matches!(job.status, JobStatus::Queued))
            .unwrap_or(self.jobs.len());
        self.jobs.insert(at, job);
        self.featured_job = Some(id);
        self.paused = false;
        self.start_next(cx);
    }

    pub fn resume_queue(&mut self, cx: &mut Context<Self>) {
        self.paused = false;
        self.start_next(cx);
    }

    pub fn repeat(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.needs_setup() {
            self.page = Page::Separate;
            cx.notify();
            return;
        }
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let (input, models, settings, preview) = (
            job.input.clone(),
            job.models.clone(),
            job.settings.clone(),
            job.preview,
        );
        let id = self.next_serial();
        let mut job = Job::new(id, input, models, settings);
        job.preview = preview;
        self.jobs.push(job);
        self.paused = false;
        self.save_queue();
        self.start_next(cx);
    }

    pub fn cancel(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        if matches!(job.status, JobStatus::Queued) {
            job.status = JobStatus::Cancelled;
            self.save_job(id, cx);
        } else if let Some(cancel) = job.cancel.take() {
            job.cancel_requested = cancel.send(()).is_ok();
            self.save_queue();
        }
        cx.notify();
    }

    fn start_next(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.paused
            || self.quitting
            || self.needs_setup()
            || self
                .jobs
                .iter()
                .any(|job| matches!(job.status, JobStatus::Running(_)))
        {
            return;
        }
        let Some(job) = self
            .jobs
            .iter_mut()
            .find(|job| matches!(job.status, JobStatus::Queued))
        else {
            return;
        };
        let (sender, receiver) = oneshot::channel();
        job.cancel = Some(sender);
        job.status = JobStatus::Running(Stage::Preparing);
        job.started = Some(Instant::now());
        let id = job.id;
        self.featured_job = Some(id);
        let (input, models, settings, preview) = (
            job.input.clone(),
            job.models.clone(),
            job.settings.clone(),
            job.preview,
        );
        let (updates, mut progress) = mpsc::unbounded_channel();
        let work = self.runtime.spawn(async move {
            let length = audio::inspect(&input).await.ok().and_then(|i| i.seconds());
            if let Some(length) = length {
                let _ = updates.send(Update::Length(length));
            }
            // Take the excerpt from a third of the way in, where songs usually sing.
            let excerpt = preview.then(|| {
                let latest = (length.unwrap_or(0.) - PREVIEW_SECONDS).max(0.);
                ((length.unwrap_or(0.) / 3.).min(latest), PREVIEW_SECONDS)
            });
            separation::separate(
                separation::Request {
                    input: &input,
                    models: &models,
                    settings: &settings,
                    excerpt,
                },
                receiver,
                |stage| {
                    let _ = updates.send(Update::Stage(stage));
                },
            )
            .await
        });
        // Keeps elapsed and remaining time moving.
        cx.spawn(async move |entity, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let running = entity.update(cx, |this, cx| {
                    let running = this
                        .jobs
                        .iter()
                        .any(|job| job.id == id && matches!(job.status, JobStatus::Running(_)));
                    if running {
                        cx.notify();
                    }
                    running
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            while let Some(update) = progress.recv().await {
                let _ = entity.update(cx, |this, cx| {
                    if let Some(job) = this.jobs.iter_mut().find(|job| job.id == id) {
                        match update {
                            Update::Length(length) => job.audio_seconds = Some(length),
                            Update::Stage(stage) => {
                                if let Stage::Separating(index) = stage {
                                    job.model_index = index;
                                }
                                job.status = JobStatus::Running(stage);
                            }
                        }
                        cx.notify();
                    }
                });
            }
            let result = work.await;
            let _ = entity.update(cx, |this, cx| this.finish_job(id, result, cx));
        })
        .detach();
    }

    fn finish_job(
        &mut self,
        id: u64,
        result: Result<anyhow::Result<Separated>, tokio::task::JoinError>,
        cx: &mut Context<Self>,
    ) {
        let (notify, open) = (self.settings.notify, self.settings.open_folder);
        let mut preview_ready = false;
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
            job.cancel = None;
            job.took = job.started.map(|at| at.elapsed().as_secs_f64());
            job.status = match result {
                Ok(Ok(separated)) => {
                    job.labels = separated.labels;
                    job.peak_memory = separated.peak_memory;
                    JobStatus::Completed(separated.files)
                }
                Ok(Err(_)) if job.cancel_requested => JobStatus::Cancelled,
                Ok(Err(error)) => {
                    tracing::warn!(job = id, error = %error, "Separation failed");
                    JobStatus::Failed(format!("{error:#}"))
                }
                Err(error) => JobStatus::Failed(error.to_string()),
            };
            let name = filename(&job.input);
            match &job.status {
                JobStatus::Completed(_) if job.preview => preview_ready = true,
                JobStatus::Completed(stems) => {
                    if notify {
                        tools::notify("Separation finished", &name);
                    }
                    if open && let Some(directory) = stems.first().and_then(|p| p.parent()) {
                        cx.open_with_system(directory);
                    }
                }
                JobStatus::Failed(_) if notify => tools::notify("Separation failed", &name),
                _ => {}
            }
        }
        self.save_job(id, cx);
        if preview_ready {
            self.listen(id, cx);
        }
        self.start_next(cx);
    }

    // ---- listening ----

    /// Opens the mixer with the original and the stems of every job on this song.
    pub fn listen(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let (input, preview) = (job.input.clone(), job.preview);
        // This job first, then other results for the same song, newest first.
        let mut jobs = vec![job];
        jobs.extend(self.jobs.iter().rev().filter(|other| {
            other.id != id && other.input == input && other.preview == preview && !preview
        }));
        let mut seen = Vec::new();
        jobs.retain(|job| {
            let key = (job.model_name(), job.settings.preset);
            let keep = matches!(job.status, JobStatus::Completed(_)) && !seen.contains(&key);
            if keep {
                seen.push(key);
            }
            keep
        });
        let compare = jobs.len() > 1;
        let mut tracks = Vec::new();
        // A preview is an excerpt, so the full original would not line up.
        if !preview && input.is_file() {
            tracks.push(Track::new(input.clone(), "Original", ""));
        }
        for job in jobs {
            let JobStatus::Completed(stems) = &job.status else {
                continue;
            };
            for (index, path) in stems.iter().enumerate() {
                if !path.is_file() || tracks.len() >= MOST_LANES {
                    continue;
                }
                let stem = job.label(index, path);
                let label = if compare {
                    format!("{stem} · {}", job.model_name())
                } else {
                    stem.clone()
                };
                let mut track = Track::new(path.clone(), label, stem);
                track.muted = job.id != id;
                tracks.push(track);
            }
        }
        if !tracks.iter().any(|track| !track.stem.is_empty()) {
            self.notice = Some("The exported stems were moved or deleted.".into());
            cx.notify();
            return;
        }
        self.page = Page::Listen;
        self.open_player(input, tracks, true, 0., false, cx);
    }

    fn open_player(
        &mut self,
        source: PathBuf,
        tracks: Vec<Track>,
        mixer_view: bool,
        at: f64,
        play: bool,
        cx: &mut Context<Self>,
    ) {
        self.player = None;
        cx.notify();
        let rate = match player::output_rate() {
            Ok(rate) => rate,
            Err(error) => {
                self.notice = Some(format!("Playback is unavailable. {error}"));
                return;
            }
        };
        let serial = self.next_serial();
        let paths: Vec<PathBuf> = tracks.iter().map(|track| track.path.clone()).collect();
        self.player = Some(Player {
            source,
            mixer_view,
            tracks,
            engine: None,
            serial,
            original: false,
            view: (0., 1.),
            looped: None,
            pending: (at, play),
        });
        let work = self.runtime.spawn(async move {
            let mut decoded = Vec::new();
            for path in paths {
                decoded.push(Arc::new(audio::decode_stereo(&path, rate).await?));
            }
            anyhow::Ok(decoded)
        });
        cx.spawn(async move |entity, cx| {
            let decoded = work.await;
            let started = entity.update(cx, |this, cx| {
                cx.notify();
                let Some(player) = this.player.as_mut().filter(|p| p.serial == serial) else {
                    return false;
                };
                let engine = match decoded {
                    Ok(Ok(tracks)) => Engine::new(tracks, rate),
                    Ok(Err(error)) => Err(error),
                    Err(error) => Err(error.into()),
                };
                match engine {
                    Ok(engine) => {
                        let (at, play) = player.pending;
                        player.engine = Some(engine);
                        player.seek(at);
                        player.apply();
                        player.set_playing(play);
                        true
                    }
                    Err(error) => {
                        this.player = None;
                        this.notice = Some(format!("Playback failed. {error:#}"));
                        false
                    }
                }
            });
            if !matches!(started, Ok(true)) {
                return;
            }
            // Redraws the playhead while this player is the current one.
            let mut was_playing = true;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                let current = entity.update(cx, |this, cx| {
                    let player = this.player.as_ref().filter(|p| p.serial == serial)?;
                    let playing = player.playing();
                    if playing || was_playing {
                        cx.notify();
                    }
                    Some(playing)
                });
                match current {
                    Ok(Some(playing)) => was_playing = playing,
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// Plays or pauses a single file.
    pub fn toggle_preview(&mut self, path: &Path, cx: &mut Context<Self>) {
        match self.player.as_mut() {
            Some(player) if !player.mixer_view && player.source == path => {
                let playing = player.playing();
                player.set_playing(!playing);
                cx.notify();
            }
            _ => self.play_file(path, 0., cx),
        }
    }

    pub fn play_file(&mut self, path: &Path, at: f64, cx: &mut Context<Self>) {
        let track = Track::new(path.to_owned(), filename(path), "");
        self.open_player(path.to_owned(), vec![track], false, at, true, cx);
    }

    /// Length of the loaded song.
    pub fn player_length(&self) -> Option<f64> {
        let player = self.player.as_ref()?;
        player
            .tracks
            .iter()
            .filter_map(|track| match self.waves.get(&track.path) {
                Some(WaveState::Ready(wave)) => Some(wave.seconds),
                _ => None,
            })
            .reduce(f64::max)
    }

    /// Zooms the mixer around the playhead.
    pub fn zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let length = self.player_length().unwrap_or(0.);
        let Some(player) = self.player.as_mut().filter(|p| p.mixer_view) else {
            return;
        };
        let (from, to) = player.view;
        let span = ((to - from) * factor).clamp(0.01, 1.);
        let centre = if length > 0. {
            (player.position() / length) as f32
        } else {
            0.5
        };
        let from = (centre - span / 2.).clamp(0., 1. - span);
        player.view = (from, from + span);
        cx.notify();
    }

    /// Moves the zoomed window by a fraction of its width.
    pub fn pan(&mut self, by: f32, cx: &mut Context<Self>) {
        if let Some(player) = &mut self.player {
            let span = player.view.1 - player.view.0;
            let from = (player.view.0 + span * by).clamp(0., 1. - span);
            player.view = (from, from + span);
            cx.notify();
        }
    }

    /// Decodes the waveforms for whatever is on screen, two files at a time.
    pub fn load_waveforms(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            if self.waves.contains_key(&path) {
                continue;
            }
            self.waves.insert(path.clone(), WaveState::Loading);
            let decoders = self.decoders.clone();
            let source = path.clone();
            let work = self.runtime.spawn(async move {
                let _permit = decoders.acquire_owned().await?;
                audio::waveform(&source).await
            });
            cx.spawn(async move |entity, cx| {
                let wave = match work.await {
                    Ok(Ok(waveform)) => WaveState::Ready(Arc::new(waveform)),
                    _ => WaveState::Unavailable,
                };
                let _ = entity.update(cx, |this, cx| {
                    this.waves.insert(path, wave);
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

pub fn all_stems_available(models: &[Model]) -> bool {
    models.first().is_some_and(|first| {
        models
            .iter()
            .all(|model| model.is_demucs() && model.stems() == first.stems())
    })
}

fn preview_directory() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("splitr/previews"))
}

pub fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
