use std::{path::{Path, PathBuf}, sync::{Mutex, MutexGuard}};

use ort::{environment::Environment, ep::{self, ExecutionProviderDispatch}, session::{Session, builder::GraphOptimizationLevel}, value::Tensor};

use crate::{Error, Files, lock};

/// Of the whole process.
static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);

/// All models share one device of WebGPU, and ONNX Runtime crashes where two
/// threads use it at once: to load, to run or to let go.
static WEBGPU: Mutex<()> = Mutex::new(());
const WEBGPU_NAME: &str = "webgpu";

fn alone(accelerator: Option<&str>) -> Option<MutexGuard<'static, ()>> {
    (accelerator == Some(WEBGPU_NAME)).then(|| lock(&WEBGPU))
}

fn environment(library: &Path) -> Result<Environment, Error> {
    let mut started = lock(&ENVIRONMENT);
    if let Some(environment) = &*started {
        return Ok(environment.clone());
    }
    let environment = ort::init_from(library).map_err(|e| Error::Runtime(e.to_string()))?.build().map_err(|e| Error::Runtime(e.to_string()))?;
    Ok(started.insert(environment).clone())
}

/// What may be faster than the processor here, by name.
fn accelerators() -> Vec<(&'static str, ExecutionProviderDispatch)> {
    if cfg!(windows) {
        vec![("directml", ep::DirectML::default().build())]
    } else if cfg!(target_os = "macos") {
        vec![("coreml", ep::CoreML::default().build())]
    } else if cfg!(target_os = "linux") {
        let cards = std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten();
        let makers: Vec<_> = cards.filter_map(|card| std::fs::read_to_string(card.path().join("device/vendor")).ok()).collect();
        let has = |maker: &str| makers.iter().any(|m| m.trim() == maker);
        let (nvidia, amd, intel) = (has("0x10de"), has("0x1002"), has("0x8086"));
        let mut found = vec![("cuda", ep::CUDA::default().build())];
        // By Vulkan, with nothing to install. A virtual machine has one that
        // is slower than the processor.
        found.extend((nvidia || amd || intel).then(|| (WEBGPU_NAME, ep::WebGPU::default().build())));
        found
    } else {
        Vec::new()
    }
}

/// Takes pictures and gives numbers, both of one shape.
pub(crate) struct Model {
    /// Always there, until it is let go of.
    session: Option<Session>,
    environment: Environment,
    file: PathBuf,
    accelerator: Option<&'static str>,
}

impl Model {
    pub(crate) fn load(files: &Files, name: &str, accelerate: bool) -> Result<Self, Error> {
        let (environment, file) = (environment(&files.library)?, files.models.join(name));
        let open = |accelerator| open(&environment, &file, accelerator);
        for (name, accelerator) in accelerate.then(accelerators).into_iter().flatten() {
            let _alone = alone(Some(name));
            match open(Some(accelerator)) {
                Ok(session) => return Ok(Self { session: Some(session), environment, file, accelerator: Some(name) }),
                Err(error) => tracing::debug!(target: "vision", name, %error, "no acceleration"),
            }
        }
        let session = open(None).map_err(|e| Error::Model(name.into(), e.to_string()))?;
        Ok(Self { session: Some(session), environment, file, accelerator: None })
    }

    pub(crate) fn is_accelerated(&self) -> bool {
        self.accelerator.is_some()
    }

    /// The first run is slow on a graphics card, which has to prepare. Where
    /// it cannot do the work, this shows too.
    pub(crate) fn prepare(&mut self, pictures: usize, width: usize, height: usize, numbers: usize) -> Result<(), Error> {
        if self.is_accelerated() { self.run(vec![0.0; 3 * pictures * width * height], width, height, numbers).map(drop) } else { Ok(()) }
    }

    pub(crate) fn runs_on(&self) -> &'static str {
        self.accelerator.unwrap_or("cpu")
    }

    /// `input` is as many pictures of `width` and `height` as it has numbers
    /// for, and `numbers` come for each.
    pub(crate) fn run(&mut self, input: Vec<f32>, width: usize, height: usize, numbers: usize) -> Result<Vec<f32>, Error> {
        let pictures = input.len() / (3 * width * height);
        let shape = [pictures as i64, 3, height as i64, width as i64];
        let run = |session: &mut Option<Session>, input: &Tensor<f32>| -> ort::Result<Vec<f32>> {
            let output = session.as_mut().expect("it is there until the end").run(ort::inputs![input])?;
            Ok(output[0].try_extract_tensor::<f32>()?.1.to_vec())
        };
        let failed = |e: ort::Error| Error::Model(self.file.display().to_string(), e.to_string());
        let input = Tensor::from_array((shape, input)).map_err(failed)?;
        let alone = alone(self.accelerator);
        let mut output = run(&mut self.session, &input);
        // Some accelerators start and then cannot do the work.
        if let (Err(error), Some(name)) = (&output, self.accelerator) {
            tracing::warn!(target: "vision", name, %error, "the acceleration fails; the processor does it");
            self.session = Some(open(&self.environment, &self.file, None).map_err(failed)?);
            self.accelerator = None;
            drop(alone);
            output = run(&mut self.session, &input);
        }
        let output = output.map_err(failed)?;
        if output.len() == numbers * pictures { Ok(output) } else { Err(Error::Model(self.file.display().to_string(), format!("{} numbers", output.len()))) }
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        let _alone = alone(self.accelerator);
        self.session = None;
    }
}

fn open(environment: &Environment, file: &Path, accelerator: Option<ExecutionProviderDispatch>) -> ort::Result<Session> {
    // The stream runs beside it: half the cores, and none kept busy waiting.
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    let mut builder = Session::builder(environment)?
        .with_optimization_level(GraphOptimizationLevel::All)?
        .with_intra_threads((cores / 2).clamp(1, 8))?
        .with_intra_op_spinning(false)?
        .with_inter_op_spinning(false)?;
    if let Some(accelerator) = accelerator {
        // DirectML needs it off.
        builder = builder.with_memory_pattern(false)?.with_execution_providers([accelerator.error_on_failure()])?;
    }
    builder.commit_from_file(file)
}
