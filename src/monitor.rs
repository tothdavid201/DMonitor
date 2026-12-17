//! Background sampling thread: polls providers, keeps min/max/avg/history and
//! publishes immutable snapshots for the UI. Also owns the CSV logger.

use crate::crash::{CrashOptions, CrashShared, CrashWatch};
use crate::model::*;
use crate::providers::{self, ProviderOptions};
use chrono::{DateTime, Local};
use std::collections::HashMap;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HISTORY_LEN: usize = 900;

pub struct Snapshot {
    pub hardware: Vec<Hardware>,
    pub tick: u64,
    pub time: DateTime<Local>,
    pub sample_ms: f64,
    pub logging: Option<PathBuf>,
    /// Why the last "start logging" failed (the folder is gone or not writable).
    pub log_error: Option<String>,
}

impl Snapshot {
    fn empty() -> Self {
        Self { hardware: Vec::new(), tick: 0, time: Local::now(), sample_ms: 0.0, logging: None, log_error: None }
    }

    pub fn find(&self, id: &str) -> Option<(&Hardware, &Sensor)> {
        for hw in &self.hardware {
            if !id.starts_with(hw.id.as_str()) {
                continue;
            }
            for g in &hw.groups {
                for s in &g.sensors {
                    if s.id == id {
                        return Some((hw, s));
                    }
                    for c in &s.children {
                        if c.id == id {
                            return Some((hw, c));
                        }
                    }
                }
            }
        }
        None
    }
}

pub enum Command {
    SetInterval(Duration),
    ResetStats,
    StartLog(PathBuf),
    StopLog,
    SetNvml(bool),
}

pub struct Monitor {
    shared: Arc<Mutex<Arc<Snapshot>>>,
    crash: Arc<Mutex<CrashShared>>,
    tx: Sender<Command>,
}

impl Monitor {
    pub fn start(ctx: eframe::egui::Context, interval: Duration, nvml: bool, crash: CrashOptions) -> Self {
        let shared = Arc::new(Mutex::new(Arc::new(Snapshot::empty())));
        let crash_shared = Arc::new(Mutex::new(CrashShared { status: crate::i18n::t("Crash watch is starting…").into(), ..Default::default() }));
        let (tx, rx) = channel();
        let s2 = shared.clone();
        let c2 = crash_shared.clone();
        std::thread::Builder::new()
            .name("dmonitor-sampler".into())
            .spawn(move || run(s2, rx, ctx, interval, nvml, crash, c2))
            .expect("spawn sampler");
        Self { shared, crash: crash_shared, tx }
    }

    pub fn crash_state(&self) -> CrashShared {
        self.crash.lock().unwrap().clone()
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.shared.lock().unwrap().clone()
    }

    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
}

#[derive(Default)]
struct Acc {
    min: f64,
    max: f64,
    sum: f64,
    n: u64,
    hist: VecDeque<f32>,
}

struct Logger {
    path: PathBuf,
    out: BufWriter<File>,
    columns: Vec<String>, // sensor ids in header order
}

fn flatten<'a>(hw: &'a [Hardware], out: &mut Vec<(&'a Hardware, &'a Sensor)>) {
    for h in hw {
        for g in &h.groups {
            for s in &g.sensors {
                out.push((h, s));
                for c in &s.children {
                    out.push((h, c));
                }
            }
        }
    }
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

impl Logger {
    fn create(path: PathBuf, hw: &[Hardware]) -> std::io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut out = BufWriter::new(File::create(&path)?);
        out.write_all("\u{FEFF}".as_bytes())?; // UTF-8 BOM so Excel shows °C correctly
        let mut flat = Vec::new();
        flatten(hw, &mut flat);
        let mut header = vec!["Time".to_string()];
        let mut columns = Vec::new();
        for (h, s) in flat {
            let unit = s.unit.suffix(false);
            let label = if unit.is_empty() {
                format!("{} / {}", h.name, s.name)
            } else {
                format!("{} / {} [{}]", h.name, s.name, unit)
            };
            header.push(csv_escape(&label));
            columns.push(s.id.clone());
        }
        writeln!(out, "{}", header.join(","))?;
        out.flush()?;
        Ok(Self { path, out, columns })
    }

    fn write(&mut self, snap_time: &DateTime<Local>, hw: &[Hardware]) {
        let mut flat = Vec::new();
        flatten(hw, &mut flat);
        let map: HashMap<&str, Option<f64>> = flat.iter().map(|(_, s)| (s.id.as_str(), s.value)).collect();
        let mut row = vec![snap_time.format("%Y-%m-%d %H:%M:%S").to_string()];
        for id in &self.columns {
            row.push(match map.get(id.as_str()).copied().flatten() {
                Some(v) => format!("{:.3}", v),
                None => String::new(),
            });
        }
        let _ = writeln!(self.out, "{}", row.join(","));
        let _ = self.out.flush();
    }
}

fn run(
    shared: Arc<Mutex<Arc<Snapshot>>>,
    rx: Receiver<Command>,
    ctx: eframe::egui::Context,
    interval: Duration,
    nvml: bool,
    crash_opts: CrashOptions,
    crash_shared: Arc<Mutex<CrashShared>>,
) {
    let mut interval = interval;
    let mut opts = ProviderOptions { nvml };
    let mut providers = providers::create_all(&opts);
    let mut acc: HashMap<String, Acc> = HashMap::new();
    let mut tick: u64 = 0;
    let mut logger: Option<Logger> = None;
    let mut pending_log: Option<PathBuf> = None;
    let mut log_error: Option<String> = None;
    // A provider that panicked is left out from then on: one broken sensor source must not stop
    // every reading (the panic is still recorded for Crash Watch by the panic hook).
    let mut broken: Vec<bool> = vec![false; providers.len()];
    // Prime rate counters so the first visible sample is meaningful (at start and after the
    // providers are rebuilt).
    let prime = |providers: &mut Vec<Box<dyn providers::Provider>>| {
        let mut tmp = Vec::new();
        for p in providers.iter_mut() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.update(&mut tmp)));
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    prime(&mut providers);
    // Analyse how the previous session ended, then start the black-box recorder.
    let mut watch = CrashWatch::start(crash_opts, crash_shared);
    ctx.request_repaint();
    loop {
        let start = Instant::now();
        let mut list = Vec::new();
        for (p, broken) in providers.iter_mut().zip(broken.iter_mut()) {
            if !*broken && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.update(&mut list))).is_err() {
                *broken = true;
            }
        }
        let mut hardware = providers::merge(list);
        tick += 1;

        for hw in &mut hardware {
            for g in &mut hw.groups {
                for s in &mut g.sensors {
                    s.for_each_mut(&mut |s: &mut Sensor| {
                        // NaN or infinity (e.g. a battery that reports a full capacity of 0)
                        // is no reading: it would stick in the average and the graph.
                        if s.value.is_some_and(|v| !v.is_finite()) {
                            s.value = None;
                        }
                        let a = acc.entry(s.id.clone()).or_insert_with(|| Acc {
                            min: f64::INFINITY,
                            max: f64::NEG_INFINITY,
                            ..Default::default()
                        });
                        if let Some(v) = s.value {
                            a.min = a.min.min(v);
                            a.max = a.max.max(v);
                            a.sum += v;
                            a.n += 1;
                            a.hist.push_back(v as f32);
                        } else if let Some(&last) = a.hist.back() {
                            a.hist.push_back(last);
                        }
                        while a.hist.len() > HISTORY_LEN {
                            a.hist.pop_front();
                        }
                        if a.n > 0 {
                            s.stats = Stats {
                                min: Some(a.min),
                                max: Some(a.max),
                                avg: Some(a.sum / a.n as f64),
                                history: a.hist.iter().copied().collect(),
                            };
                        }
                    });
                }
            }
        }

        watch.tick(&hardware);

        let now = Local::now();
        if let Some(path) = pending_log.take() {
            match Logger::create(path, &hardware) {
                Ok(l) => {
                    logger = Some(l);
                    log_error = None;
                }
                Err(e) => log_error = Some(e.to_string()),
            }
        }
        if let Some(l) = logger.as_mut() {
            l.write(&now, &hardware);
        }

        let snap = Snapshot {
            hardware,
            tick,
            time: now,
            sample_ms: start.elapsed().as_secs_f64() * 1000.0,
            logging: logger.as_ref().map(|l| l.path.clone()),
            log_error: log_error.clone(),
        };
        *shared.lock().unwrap() = Arc::new(snap);
        ctx.request_repaint();

        // Wait for the next tick while staying responsive to commands.
        let deadline = start + interval;
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            match rx.recv_timeout(deadline - now) {
                Ok(Command::SetInterval(d)) => interval = d,
                Ok(Command::ResetStats) => acc.clear(),
                Ok(Command::StartLog(p)) => {
                    pending_log = Some(p);
                    log_error = None;
                }
                Ok(Command::StopLog) => logger = None,
                Ok(Command::SetNvml(on)) => {
                    if on != opts.nvml {
                        opts.nvml = on;
                        providers = providers::create_all(&opts);
                        broken = vec![false; providers.len()];
                        prime(&mut providers);
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    watch.flush();
                    return;
                }
            }
        }
    }
}
