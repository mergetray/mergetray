import { PanelLeftIcon, ArrowLeftIcon, ArrowRightIcon } from "./Icons";
import { IconButton } from "./IconButton";

interface MainChromeProps {
  sidebarOpen: boolean;
  onToggleSidebar: () => void;
  canGoBack: boolean;
  canGoForward: boolean;
  onBack: () => void;
  onForward: () => void;
}

/** The sidebar toggle and history arrows at the left of every view's toolbar. */
export function MainChrome({
  sidebarOpen,
  onToggleSidebar,
  canGoBack,
  canGoForward,
  onBack,
  onForward,
}: MainChromeProps) {
  return (
    <div className="main-chrome">
      <IconButton
        size="standard"
        label={sidebarOpen ? "Hide sidebar" : "Show sidebar"}
        title={sidebarOpen ? "Hide sidebar (⌘B)" : "Show sidebar (⌘B)"}
        pressed={sidebarOpen}
        onClick={onToggleSidebar}
      >
        <PanelLeftIcon />
      </IconButton>
      <IconButton
        size="standard"
        label="Back"
        title="Back (⌘[)"
        disabled={!canGoBack}
        onClick={onBack}
      >
        <ArrowLeftIcon />
      </IconButton>
      <IconButton
        size="standard"
        label="Forward"
        title="Forward (⌘])"
        disabled={!canGoForward}
        onClick={onForward}
      >
        <ArrowRightIcon />
      </IconButton>
    </div>
  );
}
