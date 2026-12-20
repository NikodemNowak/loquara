import type { ReactNode } from "react";

export type IconProps = {
  size?: number | string;
  strokeWidth?: number;
  fill?: string;
  className?: string;
};

function icon(
  paths: ReactNode,
  defaults?: { fill?: string; stroke?: string; viewBox?: string },
) {
  const viewBox = defaults?.viewBox ?? "0 0 20 20";
  const defaultFill = defaults?.fill ?? "none";
  const defaultStroke = defaults?.stroke ?? "currentColor";
  return function Icon({ size = 20, strokeWidth = 1.5, fill, className }: IconProps) {
    return (
      <svg
        width={size}
        height={size}
        viewBox={viewBox}
        fill={fill ?? defaultFill}
        stroke={defaultStroke}
        strokeWidth={defaultStroke === "none" ? undefined : strokeWidth}
        strokeLinecap="round"
        strokeLinejoin="round"
        className={className}
        style={{ width: size, height: size, flexShrink: 0 }}
        aria-hidden="true"
      >
        {paths}
      </svg>
    );
  };
}

export const ArrowRight = icon(
  <>
    <path d="M4 10h12" />
    <path d="M11 5l5 5-5 5" />
  </>,
);

export const Settings = icon(
  <>
    <circle cx="10" cy="10" r="2.75" />
    <path d="M10 2.5v1.8M10 15.7v1.8M3.5 6.25l1.55.9M14.95 12.85l1.55.9M3.5 13.75l1.55-.9M14.95 7.15l1.55-.9" />
    <circle cx="10" cy="10" r="6" strokeDasharray="3.2 2.4" />
  </>,
);

export const Mic = icon(
  <>
    <rect x="7" y="2.5" width="6" height="9.5" rx="3" />
    <path d="M4.5 9.5a5.5 5.5 0 0 0 11 0" />
    <path d="M10 15v2.5M7.5 17.5h5" />
  </>,
);

export const Minus = icon(<path d="M4 10h12" />);

export const X = icon(
  <>
    <path d="M5 5l10 10" />
    <path d="M15 5L5 15" />
  </>,
);

export const Search = icon(
  <>
    <circle cx="9" cy="9" r="5.5" />
    <path d="M13.2 13.2L17 17" />
  </>,
);

export const Copy = icon(
  <>
    <rect x="6.5" y="6.5" width="9.5" height="10.5" rx="1.8" />
    <path d="M13.5 6.5V4.8A1.8 1.8 0 0 0 11.7 3H5.8A1.8 1.8 0 0 0 4 4.8v7.4A1.8 1.8 0 0 0 5.8 14h.7" />
  </>,
);

export const Play = icon(
  <path d="M6.5 4.5l9 5.5-9 5.5z" />,
);

export const Pause = icon(
  <>
    <rect x="5.5" y="4.5" width="3" height="11" rx="0.8" />
    <rect x="11.5" y="4.5" width="3" height="11" rx="0.8" />
  </>,
);

export const Trash2 = icon(
  <>
    <path d="M3.5 5.5h13" />
    <path d="M7.5 5.5V4a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v1.5" />
    <path d="M5.5 5.5l.8 10.2a1.5 1.5 0 0 0 1.5 1.3h4.4a1.5 1.5 0 0 0 1.5-1.3l.8-10.2" />
    <path d="M8.5 8.5v5.5M11.5 8.5v5.5" />
  </>,
);

export const RotateCcw = icon(
  <>
    <path d="M4.5 8.5A6 6 0 1 1 6 14.5" />
    <path d="M4.5 4.5v4h4" />
  </>,
);

export const Plus = icon(
  <>
    <path d="M10 4v12" />
    <path d="M4 10h12" />
  </>,
);

export const Check = icon(<path d="M4.2 10.5l3.8 3.8L15.8 6" />);

export const Square = icon(
  <rect x="4" y="4" width="12" height="12" rx="2.2" />,
  { fill: "currentColor", stroke: "none" },
);

export const WindowMaximize = icon(
  <rect x="4" y="4" width="12" height="12" rx="1.8" />,
);

export const Cpu = icon(
  <>
    <rect x="3" y="4" width="14" height="10" rx="1.8" />
    <path d="M7 17h6M10 14v3" />
  </>,
);

export const FolderOpen = icon(
  <>
    <path d="M3 6a1.5 1.5 0 0 1 1.5-1.5h3.3l1.7 1.7h6A1.5 1.5 0 0 1 17 7.7v7.8a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 3 15.5z" />
  </>,
);

export const ChevronDown = icon(<path d="M5.5 7.5L10 12l4.5-4.5" />);

export const ErrorCircle = icon(
  <>
    <circle cx="10" cy="10" r="7" />
    <path d="M10 6.5v4.2" />
    <circle cx="10" cy="13.5" r="0.6" fill="currentColor" stroke="none" />
  </>,
);

export const CheckCircle = icon(
  <>
    <circle cx="10" cy="10" r="7" />
    <path d="M7 10.2l2 2 4-4.2" />
  </>,
);

export const Info = icon(
  <>
    <circle cx="10" cy="10" r="7" />
    <path d="M10 9.2v4.3" />
    <circle cx="10" cy="6.6" r="0.6" fill="currentColor" stroke="none" />
  </>,
);

export const Gpu = icon(
  <>
    <rect x="3.5" y="5" width="13" height="10" rx="1.8" />
    <rect x="7" y="8" width="6" height="4" rx="0.8" />
    <path d="M6.5 3v2M10 3v2M13.5 3v2M6.5 15v2M10 15v2M13.5 15v2" />
  </>,
);

export const Bolt = icon(
  <path d="M11 2.8L5.2 11h4.6L9 17.2 14.8 9h-4.6z" />,
);

export const Target = icon(
  <>
    <circle cx="10" cy="10" r="6.8" />
    <circle cx="10" cy="10" r="3.4" />
    <circle cx="10" cy="10" r="1" fill="currentColor" stroke="none" />
  </>,
);
