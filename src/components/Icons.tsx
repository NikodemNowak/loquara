import {
  AddRegular,
  ArrowCounterclockwiseRegular,
  ArrowRightRegular,
  CheckmarkCircleRegular,
  CheckmarkRegular,
  ChevronDownRegular,
  CopyRegular,
  DeleteRegular,
  DeveloperBoardRegular,
  DesktopRegular,
  DismissRegular,
  ErrorCircleRegular,
  FlashRegular,
  InfoRegular,
  MicRegular,
  OpenFolderRegular,
  PauseRegular,
  PlayRegular,
  SearchRegular,
  SettingsRegular,
  StopFilled,
  SquareRegular,
  SubtractRegular,
  TargetArrowRegular,
} from "@fluentui/react-icons";
import type { ComponentType, CSSProperties } from "react";

type FluentComponent = ComponentType<{ style?: CSSProperties; className?: string }>;

export type IconProps = {
  size?: number | string;
  strokeWidth?: number;
  fill?: string;
  className?: string;
};

function wrap(Fluent: FluentComponent) {
  return function Icon({ size = 20, className }: IconProps) {
    return <Fluent style={{ width: size, height: size, flexShrink: 0 }} className={className} aria-hidden="true" />;
  };
}

export const ArrowRight = wrap(ArrowRightRegular);
export const Settings = wrap(SettingsRegular);
export const Mic = wrap(MicRegular);
export const Minus = wrap(SubtractRegular);
export const X = wrap(DismissRegular);
export const Search = wrap(SearchRegular);
export const Copy = wrap(CopyRegular);
export const Play = wrap(PlayRegular);
export const Pause = wrap(PauseRegular);
export const Trash2 = wrap(DeleteRegular);
export const RotateCcw = wrap(ArrowCounterclockwiseRegular);
export const Plus = wrap(AddRegular);
export const Check = wrap(CheckmarkRegular);
export const Square = wrap(StopFilled);
export const WindowMaximize = wrap(SquareRegular);
export const Cpu = wrap(DesktopRegular);
export const FolderOpen = wrap(OpenFolderRegular);
export const ChevronDown = wrap(ChevronDownRegular);
export const ErrorCircle = wrap(ErrorCircleRegular);
export const CheckCircle = wrap(CheckmarkCircleRegular);
export const Info = wrap(InfoRegular);
export const Gpu = wrap(DeveloperBoardRegular);
export const Bolt = wrap(FlashRegular);
export const Target = wrap(TargetArrowRegular);
