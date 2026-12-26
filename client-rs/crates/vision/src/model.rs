use std::{path::{Path, PathBuf}, sync::Mutex};

use ort::{environment::Environment, ep::{self, ExecutionProviderDispatch}, session::{Session, builder::GraphOptimizationLevel}, value::Tensor};

use crate::{Error, Files, lock};

/// Of the whole process.
static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);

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
        // Its graphics plugin takes any card and then fails on others.
        let intel = std::fs::read_dir("/sys/class/drm").is_ok_and(|cards| {
            cards.flatten().any(|card| std::fs::read_to_string(card.path().join("device/vendor")).is_ok_and(|v| v.trim() == "0x8086"))
        });
        let mut found = vec![("cuda", ep::CUDA::default().build())];
        found.extend(intel.then(|| ("openvino", ep::OpenVINO::default().with_device_type("GPU").build())));
        found
    } else {
        Vec::new()
    }
}

/// Takes pictures and gives numbers, both of one shape.
pub(crate) struct Model {
    session: Session,
    environment: Environment,
    file: PathBuf,
    /// Of one picture.
    shape: Vec<i64>,
    numbers: usize,
    accelerator: Option<&'static str>,
}

impl Model {
    pub(crate) fn load(files: &Files, name: &str, shape: Vec<i64>, numbers: usize, accelerate: bool) -> Result<Self, Error> {
        let (environment, file) = (environment(&files.library)?, files.models.join(name));
        let open = |accelerator| open(&environment, &file, accelerator);
        for (name, accelerator) in accelerate.then(accelerators).into_iter().flatten() {
            match open(Some(accelerator)) {
                Ok(session) => return Ok(Self { session, environment, file, shape, numbers, accelerator: Some(name) }),
                Err(error) => tracing::debug!(target: "vision", name, %error, "no acceleration"),
            }
        }
        let session = open(None).map_err(|e| Error::Model(name.into(), e.to_string()))?;
        Ok(Self { session, environment, file, shape, numbers, accelerator: None })
    }

    pub(crate) fn runs_on(&self) -> &'static str {
        self.accelerator.unwrap_or("cpu")
    }

    pub(crate) fn run(&mut self, input: Vec<f32>, pictures: usize) -> Result<Vec<f32>, Error> {
        let mut shape = vec![pictures as i64];
        shape.extend(&self.shape);
        let run = |session: &mut Session, input: &Tensor<f32>| -> ort::Result<Vec<f32>> {
            let output = session.run(ort::inputs![input])?;
            Ok(output[0].try_extract_tensor::<f32>()?.1.to_vec())
        };
        let failed = |e: ort::Error| Error::Model(self.file.display().to_string(), e.to_string());
        let input = Tensor::from_array((shape, input)).map_err(failed)?;
        let mut output = run(&mut self.session, &input);
        // Some accelerators start and then cannot do the work.
        if let (Err(error), Some(name)) = (&output, self.accelerator.take()) {
            tracing::warn!(target: "vision", name, %error, "the acceleration fails; the processor does it");
            self.session = open(&self.environment, &self.file, None).map_err(failed)?;
            output = run(&mut self.session, &input);
        }
        let output = output.map_err(failed)?;
        if output.len() == self.numbers * pictures { Ok(output) } else { Err(Error::Model(self.file.display().to_string(), format!("{} numbers", output.len()))) }
    }
}

fn open(environment: &Environment, file: &Path, accelerator: Option<ExecutionProviderDispatch>) -> ort::Result<Session> {
    // The stream runs beside it: half the cores, and none kept busy waiting.
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    let mut builder = Session::builder(environment)?
        .with_optimization_level(GraphOptimizationLevel::All)?
        .with_intra_threads((cores / 2).clamp(1, 4))?
        .with_intra_op_spinning(false)?
        .with_inter_op_spinning(false)?;
    if let Some(accelerator) = accelerator {
        // DirectML needs it off.
        builder = builder.with_memory_pattern(false)?.with_execution_providers([accelerator.error_on_failure()])?;
    }
    builder.commit_from_file(file)
}
