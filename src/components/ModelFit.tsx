import { Bolt, Cpu, Gpu, Target } from "./Icons";
import { useI18n, type TranslationKey } from "../lib/i18n";
import type { HardwareInfo, ModelDescriptor } from "../lib/types";

/**
 * How a model suits this machine, drawn rather than explained.
 *
 * The scores come from measurements on real dictation (FLEURS Polish and
 * English, and the author's own takes): the accurate model makes 2.8% word
 * errors in Polish and the fast one 6.3%; the accurate one decodes ten
 * seconds of speech in about 0.1 s on a graphics card and 2.5 s on a
 * processor, the fast one in about 0.5 s anywhere.
 */
function modelScores(tier: ModelDescriptor["tier"], hardware: HardwareInfo | undefined) {
  const gpu = Boolean(hardware?.gpu?.dedicated);
  if (tier === "accurate") return { accuracy: 5, speed: gpu ? 4 : 1 };
  return { accuracy: 3, speed: 5 };
}

function Dots({ value, label }: { value: number; label: string }) {
  return (
    <span
      className="model-fit__meter"
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={5}
      aria-valuenow={value}
    >
      {Array.from({ length: 5 }, (_, index) => (
        <i key={index} className={index < value ? "on" : ""} />
      ))}
    </span>
  );
}

/** Accuracy and speed of one model on this machine, as two short meters. */
export function ModelTraits({
  tier,
  hardware,
}: {
  tier: ModelDescriptor["tier"];
  hardware: HardwareInfo | undefined;
}) {
  const { t } = useI18n();
  const { accuracy, speed } = modelScores(tier, hardware);
  return (
    <span className="model-fit">
      <span className="model-fit__row">
        <Target size={14} />
        <span className="model-fit__label">{t("models.fit.accuracy")}</span>
        <Dots value={accuracy} label={t("models.fit.accuracy")} />
      </span>
      <span className={`model-fit__row${speed <= 1 ? " model-fit__row--weak" : ""}`}>
        <Bolt size={14} />
        <span className="model-fit__label">{t("models.fit.speed")}</span>
        <Dots value={speed} label={t("models.fit.speed")} />
      </span>
    </span>
  );
}

/** One line naming what the app found: the graphics card, or the processor. */
export function HardwareChip({ hardware }: { hardware: HardwareInfo | undefined }) {
  const { t } = useI18n();
  if (!hardware) return null;
  const gpu = hardware.gpu?.dedicated ? hardware.gpu : null;
  return (
    <span
      className="hardware-chip"
      title={t(gpu ? "models.hardware.gpuHint" : "models.hardware.cpuHint")}
    >
      {gpu ? <Gpu size={15} /> : <Cpu size={15} />}
      <span>
        {gpu
          ? gpu.memoryGb >= 1
            ? t("models.hardware.gpu", { name: gpu.name, memory: Math.round(gpu.memoryGb) })
            : gpu.name
          : t("models.hardware.cpu", { threads: hardware.cpuThreads })}
      </span>
    </span>
  );
}

/** Why the recommended model was picked, in a few words. */
export function recommendationReason(
  tier: ModelDescriptor["tier"],
  hardware: HardwareInfo | undefined,
): TranslationKey {
  const gpu = Boolean(hardware?.gpu?.dedicated);
  if (tier === "accurate") return gpu ? "models.reason.accurateGpu" : "models.reason.accurateCpu";
  return gpu ? "models.reason.fastGpu" : "models.reason.fastCpu";
}
