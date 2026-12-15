//! What this machine can run a model on, and which model that makes sensible.
//!
//! The engine's compute backends (a CPU module per instruction-set tier and,
//! on Windows, Vulkan) are loaded once per process. A graphics card shows up
//! as a Vulkan device; a machine without one, or without a Vulkan driver,
//! simply lists the processor.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use transcribe_cpp::DeviceType;

static CPU_ONLY: AtomicBool = AtomicBool::new(false);

/// Keeps every graphics driver out of this process: only the CPU backend is
/// registered. Must be called before anything touches the engine.
pub fn restrict_to_cpu() {
    CPU_ONLY.store(true, Ordering::SeqCst);
}

/// Registers the backend modules exactly once, before any device query or
/// model load. Later calls return the first outcome.
pub fn ensure_backends() -> Result<(), String> {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| {
        transcribe_cpp::disable_logging();
        if CPU_ONLY.load(Ordering::SeqCst) {
            transcribe_cpp::init_backends_with(None::<&std::path::Path>, transcribe_cpp::BackendMask::CPU)
        } else {
            transcribe_cpp::init_backends_default()
        }
        .map_err(|error| error.to_string())
    })
    .clone()
}

/// The graphics processor a model would run on, if any.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: String,
    /// Reported graphics memory in GiB, or 0 when the driver does not say.
    pub memory_gb: f32,
    /// A card of its own rather than graphics built into the processor.
    pub dedicated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    /// The best graphics processor found, dedicated ones first.
    pub gpu: Option<Gpu>,
    pub cpu_threads: usize,
    pub recommended_model: String,
}

/// Probed once: devices do not come and go while the app runs, and a
/// Vulkan enumeration costs tens of milliseconds.
///
/// In the app the probe runs in a child process ([`crate::worker`]), because
/// enumerating devices loads the graphics driver, and a driver that crashes
/// there must not take the app down with it. A probe that fails or crashes
/// reports no GPU, which leads to the model that runs anywhere.
pub fn detect() -> &'static Hardware {
    static HARDWARE: OnceLock<Hardware> = OnceLock::new();
    HARDWARE.get_or_init(|| {
        if crate::worker::enabled() {
            crate::worker::probe_hardware().unwrap_or_else(|| describe(None))
        } else {
            probe_here()
        }
    })
}

/// Enumerates the devices in this process.
pub fn probe_here() -> Hardware {
    let gpus = if ensure_backends().is_ok() { gpus() } else { Vec::new() };
    describe(best_gpu(gpus))
}

fn describe(gpu: Option<Gpu>) -> Hardware {
    Hardware {
        recommended_model: recommend(gpu.as_ref()).to_owned(),
        gpu,
        cpu_threads: std::thread::available_parallelism().map(|count| count.get()).unwrap_or(4),
    }
}

/// The model this machine should use.
pub fn recommended_model() -> &'static str {
    crate::models::spec(&detect().recommended_model)
        .map(|spec| spec.key)
        .unwrap_or_else(crate::models::default_model)
}

/// The dedicated graphics card a model should run on, if the machine has
/// one: the one with the most memory.
pub fn dedicated_gpu_device() -> Option<transcribe_cpp::Device> {
    ensure_backends().ok()?;
    transcribe_cpp::devices()
        .into_iter()
        .filter(|device| device.device_type == DeviceType::Gpu)
        .max_by_key(|device| device.memory_total)
}

fn gpus() -> Vec<Gpu> {
    transcribe_cpp::devices()
        .into_iter()
        .filter(|device| matches!(device.device_type, DeviceType::Gpu | DeviceType::Igpu))
        .map(|device| Gpu {
            name: if device.description.is_empty() { device.name } else { device.description },
            memory_gb: device.memory_total as f32 / (1u64 << 30) as f32,
            dedicated: device.device_type == DeviceType::Gpu,
        })
        .collect()
}

fn best_gpu(mut gpus: Vec<Gpu>) -> Option<Gpu> {
    gpus.sort_by(|a, b| b.dedicated.cmp(&a.dedicated).then(b.memory_gb.total_cmp(&a.memory_gb)));
    gpus.into_iter().next()
}

/// The accurate model needs a graphics card of its own with room for its
/// weights; anything less gets the model that is quick on a processor. An
/// integrated GPU still speeds up the small model, so it is not wasted.
fn recommend(gpu: Option<&Gpu>) -> &'static str {
    let accurate = crate::models::CATALOGUE
        .iter()
        .find(|spec| spec.tier == crate::models::Tier::Accurate);
    match (gpu, accurate) {
        (Some(gpu), Some(spec)) if gpu.dedicated && gpu.memory_gb >= spec.min_vram_gb => spec.key,
        _ => crate::models::default_model(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(dedicated: bool, memory_gb: f32) -> Gpu {
        Gpu { name: "test".into(), memory_gb, dedicated }
    }

    #[test]
    fn a_dedicated_card_with_room_gets_the_accurate_model() {
        assert_eq!(recommend(Some(&gpu(true, 16.0))), "cohere-2b");
        assert_eq!(recommend(Some(&gpu(true, 4.0))), "cohere-2b");
    }

    #[test]
    fn a_processor_alone_or_a_small_gpu_gets_the_fast_model() {
        assert_eq!(recommend(None), "cohere-nano");
        assert_eq!(recommend(Some(&gpu(true, 2.0))), "cohere-nano");
        assert_eq!(recommend(Some(&gpu(false, 16.0))), "cohere-nano");
    }

    #[test]
    fn a_dedicated_card_is_preferred_over_integrated_graphics() {
        let best = best_gpu(vec![gpu(false, 32.0), gpu(true, 8.0)]).unwrap();
        assert!(best.dedicated);
    }
}
