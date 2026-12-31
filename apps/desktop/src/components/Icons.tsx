import { useId, type SVGProps } from "react";
import oracleWizard from "../assets/oracle-wizard.png";

type IconProps = SVGProps<SVGSVGElement>;

function Icon({ children, ...props }: IconProps) {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      {...props}
    >
      {children}
    </svg>
  );
}

/** A commit on a line, as GitHub draws it in a timeline. */
export const CommitIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="8" cy="8" r="2.6" />
    <path d="M1.5 8h3.9M10.6 8h3.9" />
  </Icon>
);
export const PlusIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M8 3v10M3 8h10" />
  </Icon>
);
export const SnoozeIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2 9h4l-4 5h4M9 2h5l-5 6h5" />
  </Icon>
);
export const CloseIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M4 4l8 8M12 4l-8 8" />
  </Icon>
);
export const ExpandIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M9.5 3H13v3.5M13 3L9 7M6.5 13H3V9.5M3 13l4-4" />
  </Icon>
);
export const CollapseIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M12.5 7H9V3.5M9 7l4-4M3.5 9H7v3.5M7 9l-4 4" />
  </Icon>
);
export const ChevronIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M6 4l4 4-4 4" />
  </Icon>
);
/** A chart drawn as a line. */
export const LineChartIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2 12l4-4.5 3 2.5 5-6" />
  </Icon>
);
/** A chart drawn as bars. */
export const BarChartIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M3.5 13V8.5M8 13V4M12.5 13V9.5" />
  </Icon>
);
export const FolderIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2 4.5A1.5 1.5 0 013.5 3h2.6l1.4 1.5h5A1.5 1.5 0 0114 6v5.5a1.5 1.5 0 01-1.5 1.5h-9A1.5 1.5 0 012 11.5z" />
  </Icon>
);
export const BranchIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="5" cy="3.5" r="1.5" />
    <circle cx="5" cy="12.5" r="1.5" />
    <circle cx="11" cy="5.5" r="1.5" />
    <path d="M5 5v6M11 7c0 2.5-3 2.5-6 4" />
  </Icon>
);
export const PullRequestIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="4.5" cy="3.5" r="1.5" />
    <circle cx="4.5" cy="12.5" r="1.5" />
    <circle cx="11.5" cy="12.5" r="1.5" />
    <path d="M4.5 5v6M11.5 11V6.5A2 2 0 009.5 4.5H7M8.5 3L7 4.5 8.5 6" />
  </Icon>
);
export const HomeIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2.5 7.5L8 3l5.5 4.5M4 6.5V13h8V6.5" />
  </Icon>
);
export const LinkIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M9.5 3H13v3.5M13 3L7.5 8.5M11 9.5V13H3V5h3.5" />
  </Icon>
);
export const IssueIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="8" cy="8" r="5.5" />
    <circle cx="8" cy="8" r="1" fill="currentColor" />
  </Icon>
);
export const LightbulbIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M6 12.5h4M6.5 14.5h3M8 1.5a4.5 4.5 0 00-2.5 8.2V11h5V9.7A4.5 4.5 0 008 1.5z" />
  </Icon>
);
/** A parcel on its way: work being delivered. */
export const PackageIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M8 1.5l6 3v7l-6 3-6-3v-7zM2 4.5l6 3 6-3M8 7.5v7M5 3l6 3" />
  </Icon>
);
export const LayersIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3" />
  </Icon>
);
export const WarningIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M8 2.5l6 11H2zM8 7v3M8 12h.01" />
  </Icon>
);
export const TerminalIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="2" y="3" width="12" height="10" rx="1.5" />
    <path d="M5 6.5l2 1.5-2 1.5M8.5 10H11" />
  </Icon>
);
/** Antigravity: an upward chevron lifting above an orbital arc. */
export const AntigravityIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M4.5 11.25L8 3.25l3.5 8" />
    <path d="M5.75 8.75h4.5" />
    <path d="M2.5 13c1.8-1 9.2-1 11 0" />
  </Icon>
);
/** Preview devices: a desktop monitor, a landscape tablet, a narrow portrait phone. */
export const MonitorIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="1.25" y="2" width="13.5" height="9" rx="1.25" />
    <path d="M5 13.75h6M8 11v2.75" />
  </Icon>
);
export const TabletIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="1.75" y="3" width="12.5" height="10" rx="1.5" />
    <path d="M12.25 7v2" />
  </Icon>
);
export const PhoneIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="4.5" y="1.25" width="7" height="13.5" rx="1.75" />
    <path d="M7 3.25h2M6.75 12.75h2.5" />
  </Icon>
);
export const PanelRightIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="2" y="3" width="12" height="10" rx="1.5" />
    <path d="M10 3v10" />
  </Icon>
);
export const PanelTopIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="2" y="3" width="12" height="10" rx="1.5" />
    <path d="M2 7h12" />
  </Icon>
);
export const PanelBottomIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="2" y="3" width="12" height="10" rx="1.5" />
    <path d="M2 9h12" />
  </Icon>
);
/** Metrics: rising bars. */
export const ChartIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2.5 13.5h11M4.5 11V8M8 11V4.5M11.5 11V6.5" />
  </Icon>
);
/** A note to yourself: a page with a folded corner. */
export const NoteIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M3.5 2.5h9v6.5l-4 4.5h-5z" />
    <path d="M12.5 9h-4v4.5M5.5 5.5h5M5.5 8h2" />
  </Icon>
);
/** A pushpin: keep a stream at the top of the sidebar. */
export const PinIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M5.5 2.5h5M6.5 2.5v4l-2 2.5h7l-2-2.5v-4M8 9v4.5" />
  </Icon>
);
export const PencilIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M10.5 2.5l3 3-8 8H2.5v-3z" />
  </Icon>
);
/** A robot's head: work an agent does. */
export const RobotIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="2.5" y="5" width="11" height="8.5" rx="2" />
    <path d="M8 5V2.5M6 9h.01M10 9h.01M6.5 11.3h3" />
  </Icon>
);
/** A person: work someone does. */
export const PersonIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="8" cy="5" r="2.6" />
    <path d="M3 14c.6-2.7 2.6-4.2 5-4.2s4.4 1.5 5 4.2" />
  </Icon>
);
export const CheckIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M3 8.5l3.2 3L13 4.5" />
  </Icon>
);
export const BeakerIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M5.5 2h5M6 2v4l-3.5 6a1.3 1.3 0 001.1 2h8.8a1.3 1.3 0 001.1-2L10 6V2M4.5 9h7" />
  </Icon>
);
/**
 * A gear: settings (from Lucide / Feather Icons, ISC/MIT; see NOTICE).
 * Drawn on a 24-unit grid, its stroke scaled to match the others.
 */
export const SettingsIcon = (props: IconProps) => (
  <Icon viewBox="0 0 24 24" strokeWidth="2.25" {...props}>
    <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" />
    <circle cx="12" cy="12" r="3" />
  </Icon>
);
export const PanelLeftIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="2" y="3" width="12" height="10" rx="1.5" />
    <path d="M6 3v10" />
  </Icon>
);
/** Automate: a clock face. */
export const ClockIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="8" cy="8" r="5.5" />
    <path d="M8 5v3l2 1.5" />
  </Icon>
);
export const ArrowLeftIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M13 8H3M7 4L3 8l4 4" />
  </Icon>
);
/** Past chats: a clock with a counter-clockwise arrow. */
export const HistoryIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2.5 8a5.5 5.5 0 101.6-3.9L2.5 5.5M2.5 3v2.5H5M8 5v3l2 1.5" />
  </Icon>
);
export const ArrowRightIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M3 8h10M9 4l4 4-4 4" />
  </Icon>
);
export const SearchIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="7" cy="7" r="4.25" />
    <path d="M10.5 10.5L14 14" />
  </Icon>
);
export const FilterIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2.5 4h11M4.5 8h7M6.5 12h3" />
  </Icon>
);
export const ChatIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2.5 4h11v7.5H8.2L5.5 14V11.5H2.5z" />
  </Icon>
);

export const CopyIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
    <path d="M10.5 5.5v-2A1 1 0 009.5 2.5h-6a1 1 0 00-1 1v6a1 1 0 001 1h2" />
  </Icon>
);
/** Fetch again: a circular arrow. */
export const RefreshIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M13.5 8a5.5 5.5 0 11-1.6-3.9M13.5 2.5v3h-3" />
  </Icon>
);
/** Undo: a counter-clockwise arrow, the mirror of Refresh. */
export const UndoIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2.5 8a5.5 5.5 0 101.6-3.9M2.5 2.5v3h3" />
  </Icon>
);
/** A merge: two branches joining. */
export const MergeIcon = (props: IconProps) => (
  <Icon {...props}>
    <circle cx="4.5" cy="3.5" r="1.5" />
    <circle cx="4.5" cy="12.5" r="1.5" />
    <circle cx="11.5" cy="9" r="1.5" />
    <path d="M4.5 5v6M4.5 5c0 2.5 2.5 4 5.5 4" />
  </Icon>
);
/** Start a command or app. */
export const PlayIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M5 3.5v9l7-4.5z" />
  </Icon>
);
/** Bring in new commits. */
export const ArrowDownIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M8 3v10M4 9l4 4 4-4" />
  </Icon>
);
export const ArrowUpIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M8 13V3M4 7l4-4 4 4" />
  </Icon>
);
/** No change: a level dash, to sit where an up or down arrow would. */
export const FlatIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M4 8h8" />
  </Icon>
);

export const StopIcon = (props: IconProps) => (
  <Icon {...props} fill="currentColor" stroke="none">
    <rect x="4" y="4" width="8" height="8" rx="1" />
  </Icon>
);

/** A box with a lid: put away, out of the lists. */
export const ArchiveIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M2 3h12v3H2zM3 6v7h10V6M6.5 8.5h3" />
  </Icon>
);
export const MoreIcon = (props: IconProps) => (
  <Icon {...props} fill="currentColor" stroke="none">
    <circle cx="3.5" cy="8" r="1.25" />
    <circle cx="8" cy="8" r="1.25" />
    <circle cx="12.5" cy="8" r="1.25" />
  </Icon>
);

export const FolderInUseIcon = () => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
    <path
      d="M1.75 4.25c0-.69.56-1.25 1.25-1.25h3.1l1.4 1.5h5.5c.69 0 1.25.56 1.25 1.25v6c0 .69-.56 1.25-1.25 1.25H3c-.69 0-1.25-.56-1.25-1.25v-7.5Z"
      stroke="currentColor"
      strokeWidth="1.3"
      strokeLinejoin="round"
    />
  </svg>
);

export const ExpandAllLinesIcon = () => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
    <path d="M8 1.5l3 3-.9.9L8.6 3.9v3H7.4v-3L5.9 5.4 5 4.5zM8 14.5l-3-3 .9-.9 1.5 1.5v-3h1.2v3l1.5-1.5.9.9z" />
  </svg>
);

export const ExpandLinesIcon = () => (
  <svg
    width="16"
    height="16"
    viewBox="0 0 16 16"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.5"
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path d="M5 6l3-3 3 3M5 10l3 3 3-3" />
  </svg>
);

export const IssueBarIcon = () => (
  <svg
    className="issue-bar-glyph"
    width="16"
    height="16"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.8"
    aria-hidden="true"
  >
    <circle cx="12" cy="12" r="9" />
    <circle cx="12" cy="12" r="2" />
  </svg>
);

export const ReviewCommentIcon = () => (
  <svg
    className="rc-ic"
    width="14"
    height="14"
    viewBox="0 0 16 16"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.5"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path d="M2.5 3.5h11v7h-6l-3 2.5v-2.5h-2z" />
  </svg>
);

export const FitWorkflowIcon = () => (
  <svg viewBox="0 0 16 16" aria-hidden>
    <path
      d="M2 6V2h4M10 2h4v4M14 10v4h-4M6 14H2v-4"
      style={{ fill: "none", stroke: "currentColor", strokeWidth: 1.5 }}
    />
  </svg>
);

export const OracleIcon = ({ size }: { size: number }) => (
  <img
    src={oracleWizard}
    alt=""
    width={size}
    height={size}
    draggable={false}
    className="shrink-0"
  />
);

/** Microphone: voice input trigger for upcoming two-way Oracle voice. */
export const MicrophoneIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="6" y="2" width="4" height="7" rx="2" />
    <path d="M3.5 7.5a4.5 4.5 0 009 0M8 12v2.5M5.5 14.5h5" />
  </Icon>
);

/** A document with a folded corner. */
export const FileIcon = (props: IconProps) => (
  <Icon {...props}>
    <path d="M9.5 1.5H4.5a1 1 0 00-1 1v11a1 1 0 001 1h7a1 1 0 001-1v-9z" />
    <path d="M9.5 1.5v3h3" />
  </Icon>
);

/** A picture: a frame with a sun and a hill. */
export const ImageIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="1.5" y="2.5" width="13" height="11" rx="1.5" />
    <circle cx="5.5" cy="6" r="1.2" />
    <path d="M14.5 11l-3.5-3.5-6.5 6" />
  </Icon>
);

/** The microphone, slashed through: muted. */
export const MicrophoneMutedIcon = (props: IconProps) => (
  <Icon {...props}>
    <rect x="6" y="2" width="4" height="7" rx="2" />
    <path d="M3.5 7.5a4.5 4.5 0 009 0M8 12v2.5M5.5 14.5h5M2.5 2l11 12" />
  </Icon>
);

/**
 * MergeTray's mark: a circle cut by three tracks, with two branching between
 * them. Filled in the current colour, so white on dark surfaces. Traced from
 * the app icon (`src-tauri/icons/icon.png`) in its own 512px coordinates.
 */
export const MergeTrayIcon = (props: IconProps) => {
  const mask = useId();
  return (
    <svg width="16" height="16" viewBox="94 92 324 324" aria-hidden="true" {...props}>
      <mask id={mask} maskUnits="userSpaceOnUse" x="94" y="92" width="324" height="324">
        <circle cx="256" cy="254" r="160" fill="#fff" />
        <g fill="none" stroke="#000" strokeWidth="30">
          <path d="M80 162H432M80 254H432M80 348H432" />
          <path d="M60 162C170 162 200 254 300 254" />
          <path d="M452 254C342 254 312 348 212 348" />
        </g>
      </mask>
      <circle cx="256" cy="254" r="160" fill="currentColor" mask={`url(#${mask})`} />
    </svg>
  );
};
