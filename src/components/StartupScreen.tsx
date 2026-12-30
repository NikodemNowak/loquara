import { useEffect, useState, type ReactNode } from "react";
import { useI18n } from "../lib/i18n";
import { errorDetail, normalizeError } from "../lib/errors";
import { Logo } from "./Logo";
import { ErrorNote } from "./Toast";
import "./StartupScreen.css";

const prefersReducedMotion = () =>
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

export function StartupScreen({
  loading,
  error,
  onRetry,
  children,
}: {
  loading: boolean;
  /** Why the app could not start; shown with a way to try again. */
  error?: unknown;
  onRetry?: () => void;
  children: ReactNode;
}) {
  const { t } = useI18n();
  const [reducedMotion, setReducedMotion] = useState(prefersReducedMotion);
  const [slow, setSlow] = useState(false);

  useEffect(() => {
    const media = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    if (!media) return;
    const changed = () => setReducedMotion(media.matches);
    media.addEventListener("change", changed);
    return () => media.removeEventListener("change", changed);
  }, []);

  useEffect(() => {
    if (!loading) {
      setSlow(false);
      return;
    }
    const timer = window.setTimeout(() => setSlow(true), 12_000);
    return () => window.clearTimeout(timer);
  }, [loading]);

  if (!loading && error !== undefined)
    return (
      <section className="startup-screen" aria-label={t("startup.failed")}>
        <div className="startup-screen__identity">
          <Logo size={90} />
          <h1>loquara</h1>
          <p>{t("startup.failed")}</p>
        </div>
        <div className="startup-screen__action">
          <ErrorNote live message={normalizeError(error)} detail={errorDetail(error)} />
          <button type="button" onClick={onRetry}>
            {t("startup.retry")}
          </button>
        </div>
      </section>
    );
  if (!loading) return children;
  return (
    <section className="startup-screen" role="status" aria-label={t("startup.starting")}>
      <div className="startup-screen__identity">
        <Logo size={90} motion={reducedMotion ? "none" : "loading"} />
        <h1>loquara</h1>
        <p>{t("startup.starting")}</p>
      </div>
      <div className="startup-screen__action">
        {slow ? (
          <>
            <p>{t("startup.slow")}</p>
            <button type="button" onClick={() => window.location.reload()}>
              {t("startup.retry")}
            </button>
          </>
        ) : null}
      </div>
    </section>
  );
}
