import { Component, createRef, type ReactNode } from "react";

import { holdSnapshot, slideDown, slideUp } from "../lib/sheet";

interface MainSheetProps {
  /** The stream or workflow showing, if any. */
  sheetId: string | null;
  children: ReactNode;
}

/** How the view is changing: a stream coming up over another view, or going back down. */
type Change = { kind: "up" | "down"; picture: HTMLElement | null } | null;

/**
 * The main area. A stream is a sheet: opening one from any other view slides
 * it up over what was showing, and leaving it for another view slides it back
 * down. Switching from one stream to another just switches. A class, for
 * `getSnapshotBeforeUpdate`: the only moment the old view is still on screen
 * once React knows it's changing.
 */
export class MainSheet extends Component<MainSheetProps> {
  private readonly main = createRef<HTMLElement>();

  override getSnapshotBeforeUpdate(previous: MainSheetProps): Change {
    const was = previous.sheetId !== null;
    const is = this.props.sheetId !== null;
    if (was === is) return null;
    return { kind: is ? "up" : "down", picture: holdSnapshot(this.main.current) };
  }

  override componentDidUpdate(_previous: MainSheetProps, _state: unknown, change: Change) {
    if (change === null) return;
    if (change.kind === "up") slideUp(this.main.current, change.picture);
    else slideDown(change.picture, this.main.current);
  }

  override render() {
    return (
      <main ref={this.main} className="main">
        {this.props.children}
      </main>
    );
  }
}
