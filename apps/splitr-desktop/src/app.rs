use gpui::{Context, PathPromptOptions};
use splitr_core::{
    audio::{self, AudioInfo},
    history::{self, Outcome, Record},
    models::{self, Model},
    separation::{self, Stage},
    settings::Settings,
    worker::{self, SetupStage},
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Separate,
    Models,
    Jobs,
    Settings,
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
    pub model: Model,
    pub settings: Settings,
    pub status: JobStatus,
    pub cancel: Option<oneshot::Sender<()>>,
    pub cancel_requested: bool,
}

pub struct Desktop {
    pub page: Page,
    pub settings: Settings,
    pub inputs: Vec<Input>,
    pub catalog: Vec<Model>,
    pub installed: Vec<String>,
    pub selected: Option<String>,
    pub jobs: Vec<Job>,
    pub job_filter: JobFilter,
    pub installing: Option<String>,
    pub download_abort: Option<tokio::task::AbortHandle>,
    pub worker_ready: bool,
    pub setup_stage: Option<SetupStage>,
    pub setup_error: Option<String>,
    pub checking_installation: bool,
    pub setup_complete: bool,
    pub setup_steps_done: u8,
    pub featured_job: Option<u64>,
    pub show_export_options: bool,
    pub show_model_picker: bool,
    setup_abort: Option<tokio::task::AbortHandle>,
    pub notice: Option<String>,
    pub toast: Option<(&'static str, Instant)>,
    pub playback: Option<tokio::process::Child>,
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
        let catalog = models::catalog().unwrap_or_else(|error| {
            notice = Some(format!("The model library could not be loaded. {error}"));
            Vec::new()
        });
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
                if this.selected.is_none() {
                    this.selected = installed.first().cloned();
                }
                for id in installed {
                    if !this.installed.contains(&id) {
                        this.installed.push(id);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        if splitr_core::tools::find("sqlite3").is_some() {
            Self::load_history(&runtime, cx);
        }
        Self {
            page: Page::Separate,
            settings,
            inputs: Vec::new(),
            catalog,
            installed: Vec::new(),
            selected: None,
            jobs: Vec::new(),
            job_filter: JobFilter::Queue,
            installing: None,
            download_abort: None,
            worker_ready: worker::is_ready(),
            setup_stage: None,
            setup_error: None,
            checking_installation: true,
            setup_complete: false,
            setup_steps_done: 0,
            featured_job: None,
            show_export_options: false,
            show_model_picker: false,
            setup_abort: None,
            notice,
            toast: None,
            playback: None,
            runtime,
            serial: 0,
        }
    }

    pub fn copy_with_feedback(
        &mut self,
        text: String,
        confirmation: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        let shown_at = Instant::now();
        self.toast = Some((confirmation, shown_at));
        let delay = cx.background_executor().timer(Duration::from_secs(3));
        cx.spawn(async move |entity, cx| {
            delay.await;
            let _ = entity.update(cx, |this, cx| {
                if this
                    .toast
                    .is_some_and(|(_, timestamp)| timestamp == shown_at)
                {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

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
        let load_history = splitr_core::tools::find("sqlite3").is_none();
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
                        SetupStage::InstallingPython | SetupStage::InstallingGpu | SetupStage::InstallingCpu => 1,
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
                if load_history && splitr_core::tools::find("sqlite3").is_some() {
                    Self::load_history(&this.runtime, cx);
                }
                match result {
                    Ok(Ok(())) => {
                        if !this.installed.contains(&id) {
                            this.installed.push(id.clone());
                        }
                        if this.selected.is_none() {
                            this.selected = Some(id);
                        }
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

    fn restore_history(&mut self, records: Vec<Record>) {
        let mut history = Vec::new();
        for record in records {
            let Some(model) = self
                .catalog
                .iter()
                .find(|model| model.id == record.model_id)
            else {
                continue;
            };
            self.serial += 1;
            history.push(Job {
                id: self.serial,
                input: record.input,
                model: model.clone(),
                settings: record.settings,
                status: match record.outcome {
                    Outcome::Completed(stems) => JobStatus::Completed(stems),
                    Outcome::Failed(error) => JobStatus::Failed(error),
                    Outcome::Cancelled => JobStatus::Cancelled,
                },
                cancel: None,
                cancel_requested: false,
            });
        }
        history.append(&mut self.jobs);
        self.jobs = history;
    }

    fn save_job(&self, id: u64, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let outcome = match &job.status {
            JobStatus::Completed(stems) => Outcome::Completed(stems.clone()),
            JobStatus::Failed(error) => Outcome::Failed(error.clone()),
            JobStatus::Cancelled => Outcome::Cancelled,
            JobStatus::Queued | JobStatus::Running(_) => return,
        };
        let record = Record {
            input: job.input.clone(),
            model_id: job.model.id.clone(),
            settings: job.settings.clone(),
            outcome,
        };
        let work = self
            .runtime
            .spawn(async move { history::append(&history::database_path()?, &record).await });
        cx.spawn(async move |entity, cx| {
            let error = match work.await {
                Ok(Ok(())) => return,
                Ok(Err(error)) => error.to_string(),
                Err(error) => error.to_string(),
            };
            let _ = entity.update(cx, |this, cx| {
                this.notice = Some(format!("Could not save job history. {error}"));
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.settings.save() {
            self.notice = Some(format!("Could not save settings. {error}"));
        }
        cx.notify();
    }

    pub fn browse_audio(&mut self, cx: &mut Context<Self>) {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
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

    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if splitr_core::tools::find("ffprobe").is_none() {
            self.notice = Some(
                "Run first-time setup to install the audio tools, then add your files.".into(),
            );
            cx.notify();
            return;
        }
        for path in paths {
            if self.inputs.iter().any(|input| input.path == path) {
                continue;
            }
            self.serial += 1;
            let id = self.serial;
            let probe_path = path.clone();
            self.inputs.push(Input {
                id,
                path,
                status: InputStatus::Inspecting,
            });
            let work = self
                .runtime
                .spawn(async move { audio::inspect(&probe_path).await });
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
        cx.notify();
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

    pub fn import_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import matching ONNX checkpoint".into()),
        });
        cx.spawn(async move |entity, cx| {
            if let Ok(Ok(Some(paths))) = response.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = entity.update(cx, |this, cx| this.install(model, Some(path), cx));
                }
            }
        })
        .detach();
    }

    pub fn install(&mut self, model: Model, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.installing.is_some() || self.setup_stage.is_some() {
            return;
        }
        self.installing = Some(model.id.clone());
        self.notice = None;
        let id = model.id.clone();
        let is_download = path.is_none();
        let work = self.runtime.spawn(async move { model.install(path).await });
        self.download_abort = is_download.then(|| work.abort_handle());
        cx.spawn(async move |entity, cx| {
            let result = work.await;
            let _ = entity.update(cx, |this, cx| {
                this.installing = None;
                this.download_abort = None;
                match result {
                    Ok(Ok(())) => {
                        this.installed.push(id.clone());
                        this.selected = Some(id);
                        this.notice = Some("Model installed and verified.".into());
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

    pub fn queue_inputs(&mut self, cx: &mut Context<Self>) {
        if self.needs_setup() {
            return;
        }
        let Some(model) = self
            .catalog
            .iter()
            .find(|model| {
                self.selected.as_ref() == Some(&model.id) && self.installed.contains(&model.id)
            })
            .cloned()
        else {
            return;
        };
        let inputs = self
            .inputs
            .iter()
            .filter(|input| matches!(input.status, InputStatus::Ready(_)))
            .map(|input| input.path.clone())
            .collect::<Vec<_>>();
        for input in inputs {
            self.queue(input, model.clone(), self.settings.clone());
        }
        self.start_next(cx);
    }

    fn queue(&mut self, input: PathBuf, model: Model, settings: Settings) {
        self.serial += 1;
        self.jobs.push(Job {
            id: self.serial,
            input,
            model,
            settings,
            status: JobStatus::Queued,
            cancel: None,
            cancel_requested: false,
        });
    }

    pub fn repeat(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.needs_setup() {
            self.page = Page::Separate;
            cx.notify();
            return;
        }
        if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
            self.queue(job.input.clone(), job.model.clone(), job.settings.clone());
            self.start_next(cx);
        }
    }

    pub fn cancel(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
            if matches!(job.status, JobStatus::Queued) {
                job.status = JobStatus::Cancelled;
            }
            if let Some(cancel) = job.cancel.take() {
                job.cancel_requested = cancel.send(()).is_ok();
            }
            if matches!(job.status, JobStatus::Cancelled) {
                self.save_job(id, cx);
            }
            cx.notify();
        }
    }

    fn start_next(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self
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
        let id = job.id;
        self.featured_job = Some(id);
        let (input, model, settings) = (job.input.clone(), job.model.clone(), job.settings.clone());
        let (stages, mut progress) = mpsc::unbounded_channel();
        let work = self.runtime.spawn(async move {
            separation::separate(&input, &model, &settings, receiver, |stage| {
                let _ = stages.send(stage);
            })
            .await
        });
        cx.spawn(async move |entity, cx| {
            while let Some(stage) = progress.recv().await {
                let _ = entity.update(cx, |this, cx| {
                    if let Some(job) = this.jobs.iter_mut().find(|job| job.id == id) {
                        job.status = JobStatus::Running(stage);
                        cx.notify();
                    }
                });
            }
            let result = work.await;
            let _ = entity.update(cx, |this, cx| {
                if let Some(job) = this.jobs.iter_mut().find(|job| job.id == id) {
                    job.cancel = None;
                    job.status = match result {
                        Ok(Ok(stems)) => {
                            if let Some(directory) = stems.first().and_then(|path| path.parent()) {
                                cx.open_with_system(directory);
                            }
                            JobStatus::Completed(stems)
                        }
                        Ok(Err(_)) if job.cancel_requested => JobStatus::Cancelled,
                        Ok(Err(error)) => {
                            tracing::warn!(job = id, error = %error, "Separation failed");
                            JobStatus::Failed(format!("{error:#}"))
                        }
                        Err(error) => JobStatus::Failed(error.to_string()),
                    };
                }
                this.save_job(id, cx);
                this.start_next(cx);
            });
        })
        .detach();
    }

    pub fn preview(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.playback = None;
        let _runtime = self.runtime.enter();
        match splitr_core::tools::command("ffplay")
            .args(["-nodisp", "-autoexit", "-loglevel", "error", "-i"])
            .arg(path)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(child) => self.playback = Some(child),
            Err(error) => self.notice = Some(format!("Playback requires FFplay. {error}")),
        }
        cx.notify();
    }
}

pub fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
