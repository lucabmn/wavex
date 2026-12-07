import type { JSX } from "@solidjs/web";

interface IconProps {
  size?: number;
  class?: string;
}

function Svg(props: IconProps & { children: JSX.Element; viewBox?: string }) {
  return (
    <svg
      width={props.size ?? 14}
      height={props.size ?? 14}
      viewBox={props.viewBox ?? "0 0 16 16"}
      fill="none"
      stroke="currentColor"
      stroke-width="1.5"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
      class={props.class}
      style={{ display: "block", flex: "none" }}
    >
      {props.children}
    </svg>
  );
}

const WAVEX_MARK_PATH =
  "M2.17,31.35 A21.81,21.81 0 0,1 21.77,0.00 L99.07,0.00 A21.81,21.81 0 0,1 118.67,12.26 L231.63,244.20 A8.39,8.39 0 0,0 239.17,248.91 L319.02,248.91 A5.03,5.03 0 0,1 323.54,256.15 L278.63,348.37 A21.81,21.81 0 0,1 259.03,360.62 L176.16,360.62 A21.81,21.81 0 0,1 156.56,348.37 Z M219.89,31.35 A21.81,21.81 0 0,1 239.49,0.00 L316.78,0.00 A21.81,21.81 0 0,1 336.39,12.26 L449.34,244.20 A8.39,8.39 0 0,0 456.88,248.91 L519.29,248.91 A5.03,5.03 0 0,1 523.81,256.15 L478.90,348.37 A21.81,21.81 0 0,1 459.30,360.62 L393.88,360.62 A21.81,21.81 0 0,1 374.27,348.37 Z M409.09,31.35 A21.81,21.81 0 0,1 428.69,0.00 L601.00,0.00 A21.81,21.81 0 0,1 620.61,12.26 L697.80,170.77 A21.81,21.81 0 0,1 697.80,189.86 L620.61,348.37 A21.81,21.81 0 0,1 601.00,360.62 L523.71,360.62 A21.81,21.81 0 0,1 504.11,329.27 L572.00,189.86 A21.81,21.81 0 0,0 572.00,170.77 L549.54,124.64 A21.81,21.81 0 0,0 529.93,112.38 L462.18,112.38 A21.81,21.81 0 0,1 442.58,100.12 Z";

export function WavexMark(props: { height?: number; class?: string }) {
  const h = () => props.height ?? 13;
  const w = () => Math.round(((h() * 700) / 361) * 10) / 10;
  return (
    <svg
      width={w()}
      height={h()}
      viewBox="0 0 700 361"
      fill="currentColor"
      aria-hidden="true"
      class={props.class}
      style={{ flex: "none", display: "block" }}
    >
      <path d={WAVEX_MARK_PATH} />
    </svg>
  );
}

export function SearchIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <circle cx="7.25" cy="7.25" r="4.75" />
      <path d="M10.75 10.75 13.75 13.75" />
    </Svg>
  );
}

export function RefreshIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="M13 8a5 5 0 1 1-1.46-3.54L13 5.75" />
      <path d="M13 2.75v3h-3" />
    </Svg>
  );
}

export function CheckIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="m3.25 8.5 3 3 6.5-7" />
    </Svg>
  );
}

export function CloseIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="m4 4 8 8" />
      <path d="m12 4-8 8" />
    </Svg>
  );
}

export function ChevronDownIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="m4.5 6.25 3.5 3.5 3.5-3.5" />
    </Svg>
  );
}

export function ChevronLeftIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="m9.75 4.25-3.75 3.75 3.75 3.75" />
    </Svg>
  );
}

export function ChevronRightIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="m6.25 4.25 3.75 3.75-3.75 3.75" />
    </Svg>
  );
}

export function ChevronsUpDownIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="m5.25 6 2.75-2.75L10.75 6" />
      <path d="m5.25 10 2.75 2.75L10.75 10" />
    </Svg>
  );
}

export function CopyIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
      <path d="M3.5 10.5H3a1.5 1.5 0 0 1-1.5-1.5V3A1.5 1.5 0 0 1 3 1.5h6A1.5 1.5 0 0 1 10.5 3v.5" />
    </Svg>
  );
}

export function MoreIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <circle cx="3.5" cy="8" r="1" fill="currentColor" stroke="none" />
      <circle cx="8" cy="8" r="1" fill="currentColor" stroke="none" />
      <circle cx="12.5" cy="8" r="1" fill="currentColor" stroke="none" />
    </Svg>
  );
}

export function TrashIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="M2.5 4.5h11" />
      <path d="M6 4.5V3.25a.75.75 0 0 1 .75-.75h2.5a.75.75 0 0 1 .75.75V4.5" stroke-linecap="butt" />
      <path d="M4.25 4.5 4.9 12.5a1.25 1.25 0 0 0 1.25 1.15h3.7a1.25 1.25 0 0 0 1.25-1.15l.65-8" stroke-linecap="butt" />
    </Svg>
  );
}

export function LinkIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="M6.67 8.67a3.33 3.33 0 0 0 5.03.36l2-2a3.33 3.33 0 0 0-4.71-4.71l-1.15 1.14" />
      <path d="M9.33 7.33a3.33 3.33 0 0 0-5.03-.36l-2 2a3.33 3.33 0 0 0 4.71 4.71l1.14-1.14" />
    </Svg>
  );
}

export function SlashCircleIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <circle cx="8" cy="8" r="5.5" />
      <path d="m4.25 4.25 7.5 7.5" stroke-linecap="butt" />
    </Svg>
  );
}

export function RotateCcwIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="M3 8a5 5 0 1 0 1.46-3.54L3 5.75" />
      <path d="M3 2.75v3h3" />
    </Svg>
  );
}

export function FilterIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="M2.5 3.75h11" />
      <path d="M4.5 8h7" />
      <path d="M6.5 12.25h3" />
    </Svg>
  );
}

export function LogOutIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="M6.25 13.25h-2a1.5 1.5 0 0 1-1.5-1.5v-7.5a1.5 1.5 0 0 1 1.5-1.5h2" />
      <path d="M10.5 10.75 13.25 8 10.5 5.25" />
      <path d="M13 8H6.25" />
    </Svg>
  );
}

export function TerminalIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="m3.5 5.25 3 2.75-3 2.75" />
      <path d="M8.25 11h4.25" />
    </Svg>
  );
}

export function AlertCircleIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <circle cx="8" cy="8" r="5.75" />
      <path d="M8 5v3.25" />
      <circle cx="8" cy="11" r="0.85" fill="currentColor" stroke="none" />
    </Svg>
  );
}

export function PanelLeftIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <rect x="2" y="2.5" width="12" height="11" rx="2" />
      <line x1="6" y1="2.5" x2="6" y2="13.5" stroke-linecap="butt" />
    </Svg>
  );
}

export function KeyboardIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <rect x="1.75" y="3.75" width="12.5" height="8.5" rx="1.75" />
      <path d="M4.5 6.5h.5M7.75 6.5h.5M11 6.5h.5M5.25 9.5h5.5" />
    </Svg>
  );
}

export function MenuIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <path d="M2.5 4.5h11" />
      <path d="M2.5 8h11" />
      <path d="M2.5 11.5h11" />
    </Svg>
  );
}

export function CheckCircleIcon(props: IconProps) {
  return (
    <Svg size={props.size} class={props.class}>
      <circle cx="8" cy="8" r="5.75" />
      <path d="m5.5 8.15 1.75 1.75 3.35-3.65" />
    </Svg>
  );
}
