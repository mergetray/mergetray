# Plan: design variants on a canvas

Status: being built. The throwaway prototype is in `prototypes/canvas`.

## Goal

Ask for a few takes on a design and get them live on one canvas. Lay them side by side or stack them, zoom in, click around in each, and switch them all between desktop, tablet and mobile. Pick one, and the rest leave the code.

One agent builds every variant in the stream's own worktree, and one dev server runs them. The canvas shows the same app several times, as the website's home page already does with `/demo/?demo=plan` and `/demo/?demo=review`.

## The flow

1. Say "show me three takes on this page" in a session, or choose **Try variations** in Build & Preview.
2. The agent builds A, B and C, then tells MergeTray they're ready.
3. Build & Preview becomes the canvas. There's no mode to turn on: the canvas is there because the stream has variants.
4. Compare them, use them, and ask for changes as usual.
5. Choose **Use B**, or say "go with B, but with A's header".
6. The agent makes the choice the real version and removes the rest. MergeTray checks, you confirm it looks right, and the normal preview returns.

## Decisions

| Question | Choice |
| --- | --- |
| Where do variants live? | Together in the stream's worktree, uncommitted until you pick |
| Who builds them? | One agent, which can see every take and make them truly different |
| How many? | Three by default, two to four allowed |
| How many sets at once? | One open set per stream |
| When does an agent start them? | Only when asked; for open-ended design work it may offer once |
| Is picking in chat enough? | Yes. "Go with B" needs no separate approval; the snapshot makes it easy to undo |
| What happens to the losers? | Removed from the code, kept in a local snapshot |
| Parallel worktrees? | Not in this version; see [Later](#later) |

## The canvas

The app's own window blocks iframes, and Build & Preview has a single native web view laid over the interface. So the canvas is a small web page of its own, shown in that view, with one iframe per variant.

- **Serving it:** the core serves the page on `127.0.0.1`, starting the first time a canvas opens. The page's address uses the preview's own host name (`localhost` or `127.0.0.1`), so the browser counts the frames as the same site and sign-in cookies keep working.
- **Frames:** each is an address plus a variant name. The canvas doesn't know how the variants were made.
- **Security:** like any preview, the canvas page gets no access to MergeTray. Picking happens in the app's own toolbar.

### Controls

| Control | Does |
| --- | --- |
| Viewport | Desktop, Tablet or Mobile. One setting, applied to every variant. Frames resize without reloading |
| Full page | Shows each page's whole height, not just one screen |
| Layout | Side by side, or stacked |
| Zoom | Scales the picture only, so it never changes a page's layout |

Desktop fills the panel today. On the canvas it needs a fixed size; start with the home page's 1280 × 800.

**Moving around:** drag or scroll to pan, and pinch to zoom. Hold Z and click to zoom in; add Option to zoom out. Double-click a variant to use it and press Esc to leave. Without this split, the frames would swallow the canvas's gestures.

**Stacked (onion skin):**

- Hold a key to flip between two variants.
- Drag a slider to fade one into the other.
- Show differences only, with everything identical in black.

### Keeping variants in step

The canvas can't read or scroll a page served from another port, so a small helper script runs inside each frame and talks to the canvas with messages. MergeTray's preview view adds it to every frame itself. Nothing is added to the person's code, so there's nothing to clean up. It does nothing outside the canvas.

- **Navigation is always shared.** When the page in use goes somewhere, the others follow. They replace their history entry, so Back follows only the page in use.
- **Scrolling** is matched by section, because takes differ in height. After a viewport change the canvas sends the last shared position again.
- **Clicks** can be repeated in the other variants. This is off by default.
- **Full page** grows the frame to the page's height. The helper pins `vh` sizes to a normal screen first, or full-height sections would grow with it.

## The variant standard

MergeTray gives the agent these rules when it starts a set:

- Put each variant in its own files, with one switch that chooses between them.
- Mark every variant file and the switch with `mergetray-variant`.
- Leave shared code alone. If a take needs to change it, copy it for that take.
- Make the takes differ in structure or approach, not just color.
- Make each one work at all three viewport sizes.
- Don't commit until the person picks.

**Choosing a variant:** the canvas names each iframe, such as `mergetray-variant:b`, and the switch reads `window.name`. The helper also sets `data-mergetray-variant="b"` on the page's root element, which is enough for takes that only change styles. The name belongs to the frame, so it should survive navigation. Don't use local or session storage, which the frames share. Server-rendered pages can't read the name, so they use a `mergetray-variant` URL parameter and must carry it through links.

With neither, the app shows the original design, so a normal browser tab still works.

## How the agent knows

- **Brief:** one line in `sessions/brief.rs`: "When the person wants to compare designs, call `start_variants` before editing."
- **`start_variants`:** opens a set and returns the standard above. Agents only read it when they need it.
- **`show_variants`:** reports the route and a name and short description for each variant. This opens the canvas. Calling it again updates the set.
- **`pick_variant`** and **`discard_variants`:** record what the person chose in chat and take the snapshot. The agent calls them only after a clear choice, never on its own preference.
- **`finish_variants`:** says cleanup is done and asks MergeTray to check it.

| The person says | The agent |
| --- | --- |
| "Show me some options" | Starts variants |
| "Make this button blue" | Makes the change |
| "Design a new onboarding page" | Offers variants once, then follows the answer |

**Try variations** takes what to explore, how many, and the current route. It continues the stream's session or starts one. The core writes the prompt, never the interface.

## Picking and cleaning up

1. **Snapshot.** Save the whole worktree, variants included.
2. **Clean up.** The agent makes the choice the real version, then removes the other variants, the switch, and anything only they used. It runs the repository's checks command, if there is one.
3. **Check.** MergeTray compares marker counts with the snapshot from before the set, and refuses to finish while any are left. The agent gets the list of files.
4. **Confirm.** The normal preview returns. Choose **Looks right** to close the set.

If cleanup stalls, a person can still close the set, so it can't block the stream for good.

**No picture yet.** Comparing the result against a picture of the chosen variant needs a screenshot of the native view. Tauri has no call for that, and the platform one needs `unsafe` code, which this project forbids.

Markers can't catch an unmarked file or dependency. The agent compares its work with the snapshot taken before the set started, and explains anything extra it leaves.

| Case | What happens |
| --- | --- |
| "Bring back C" | The agent restores it from the snapshot, as a new set |
| None of them work | **Discard all** takes a snapshot, then the agent removes every variant |
| Nobody picks | The variants stay, and the stream's next action is **Pick a variant** |
| A pull request is requested | MergeTray refuses to create, push or merge until the set closes |

An agent can still run `git commit` or `git push` itself, so that guard covers only MergeTray's own actions. The brief and the standard have to cover the rest.

## Core design

**Snapshots.** `working_tree` in `sessions/worktree_diff.rs` already captures staged, unstaged and untracked files without touching staging. Wrap its tree in a commit and keep it at `refs/mergetray/variants/<set id>/before` and `/picked`. They're local, never pushed, and removed with the stream's data. Ignored files aren't included.

**Data.** The next append-only migration (`0014` as of this writing) adds:

- `variant_sets`: stream, session, request, route, state, the two snapshots, and the pick.
- `variants`: set, position, name and description.

A set moves through `building`, `ready`, `cleaning_up`, `confirming`, then `picked` or `discarded`.

**Actions.** `StartVariants`, `ShowVariants`, `PickVariant`, `DiscardVariants`, `FinishVariants` and `ConfirmVariants`. Each has an outcome and records an event with its state change.

- An agent may start, show, pick, discard and finish variants, only in its own session's stream. The action log records that the agent made the pick.
- Only a person can confirm the final result.
- Refuse **Use B** on the canvas while the session is working, since variant files could change mid-snapshot. A pick in chat arrives during the agent's own turn, so the tool takes the snapshot before it returns and the agent starts cleanup after that.

**Readiness.** Add rules for variants ready to compare, cleanup that needs attention, and a result to confirm.

## Build order

Each step after the first is its own pull request.

1. **Canvas prototype.** Throwaway. Use the home page's demo scenes as stand-in variants. Try pan, zoom, clicking in, switching viewport, and stacking. Run it in the desktop app too, since its web view is not Chrome.
2. **Trial the standard.** No MergeTray changes. Give an agent the rules and have it build, then clean up, three takes on a real MergeTray screen. Repeat on a server-rendered project.
3. **Core.** Migration, snapshots, actions, tools, the pull request guard and readiness.
4. **Canvas in Build & Preview.** Serving, controls, and **Try variations**.
5. **Pick and clean up.** Checks, the picture, confirming, and **Discard all**.
6. **Past variants.** A quiet list with a picture of each, and restoring from a snapshot.

Stop after steps 1 and 2 if the canvas feels slow, or agents can't clean up reliably. Keep steps 3 and 4 hidden until step 5 works, so nobody starts a set they can't finish.

## Tests

Write core tests before the code, in `crates/core/tests/core/variants.rs`:

- Snapshots include staged, unstaged, untracked and deleted files, and change neither the files nor staging.
- Each state change works in order, and is refused out of order.
- A second open set, too few or too many variants, and a pick from the canvas during a working turn are refused.
- An agent's pick takes its snapshot before the tool returns, without asking for approval.
- Finishing fails while a marker remains, and reports a failed checks command.
- Creating, pushing and merging a pull request are refused while a set is open.
- Agents can't confirm a result, or touch another stream's set.
- A set survives a restart in every state.

Test the canvas's layout math with Vitest, and its gestures in a browser. A person must check the native view in the desktop app. When tools change, update `MCP.md` and the public agents guide.

## Risks

- **Shared state.** Frames share sign-in, local storage and backend data, so an action in A can show up in B. Say so on the canvas.
- **No isolation.** A build error in one take can break them all.
- **Global changes.** Takes that only change CSS variables can coexist. Different dependencies or data models can't; the agent should say so instead of forcing it.
- **Apps that refuse framing.** These need a proxy that serves the app and canvas from one address. Not in this version.
- **Frame names.** Chrome keeps them across navigation. Check the desktop web view too.
- **Automatic workflows.** A stream's workflow must not review or ship while a set is open.
- **Incomplete cleanup.** Markers, checks and the visual comparison reduce this but don't prove it. The normal code review still matters.

## Later

- Parallel worktrees for takes that can't share code. Each is another address on the same canvas.
- Pointing at part of a variant to comment on it.
- Dragging a frame's edge to resize every variant together.

## Open question

Is double-click to enter and Esc to leave right, given that many apps use Esc themselves?
