---
title: Design
description: Start a stream’s web servers or iOS app, change its styles on a canvas, and stop their resources.
sidebar:
  order: 4
---

Open **Design** in the stream and choose **Start**. The first time, an agent works out what the repository can run: each web page it serves, such as a web app and its docs, becomes a **server** with its own command. When it asks to save what it found, or has a question, answer it in **Design**. Choose **Show session** to follow setup. If it finds one server, it starts. With several, Design lists them with what each runs, and you choose **Start** on the one you want.

:::note
Web previews (`localhost`) and iOS Simulator previews aren’t available for streams hosted on another Mac yet. See [Remote access](/docs/integrations/remote-access/).
:::

A stream can run several servers at once. With more than one, the button beside **Address** shows which server’s page you’re looking at. Choose it to switch to another server; each keeps its own page and address. **Start**, **Shutdown**, and **Show output** act on the server you’re looking at.

Design keeps your layout by default. To give the tools more room by temporarily hiding the sidebar, turn on **Expand Design** under **Settings → General → Alpha**. Your layout comes back when Design is no longer showing.

Drag a tool tab along the strip to reorder it. Drop it near a panel edge to split the panel, or drop it on another tab strip to move it into that group. Drag the divider to resize the panels. For example, drop **Code** to the right of **Sessions** to see your changes and the conversation side by side. The **View** menu lists open and hidden panels. Select an open panel to go to its tab, or select a hidden panel to bring it back. The menu also has keyboard-accessible commands for arranging the selected panel.

Each tab has a **⋮** button: always on the selected tab, and on the others when you hover. It opens **Hide panel** and **Undock**. **Undock** moves the panel into a window of its own, which you can put anywhere, including on another display. An undocked window has a full dock of its own: drag tabs within it to split and group them, as in the main window. Drag a tab out of any window and let go over another to move it there, beside a panel or into its tabs, or over the desktop to undock it there. Choose **Dock** from the same button, or close the window, to put its panels back.

Every stream uses the same tool layout, remembered on this device, including tab order, pane sizes, and closed tools. Rearranging the tools in one stream changes them in all of them, and your arrangement comes back when you restart MergeTray.

To keep a layout to come back to, arrange the tools and choose **View → Save layout as default**. Choose **View → Reset layout** to return every stream to the default, or to the built-in layout if you haven’t saved one. Resetting also docks any undocked panels back into the main window. The default is kept on this device. If a layout includes a tool MergeTray no longer has, streams open with the rest of the layout.

## Open the page

MergeTray uses the server’s configured URL or looks for an address in its output. If the page hasn’t appeared, choose **Show output** and check whether the server started and which address it printed. Choose **Open detected URL** when offered, or enter an HTTP or HTTPS URL in **Address**. You can also enter an address for a server you already have running.

## Preview an iOS app

For an iOS app, a server runs the app in an iOS Simulator instead of serving a page, and Design shows the simulator in its device frame. When setup finds no web page in an Xcode project, it writes a server that makes a simulator for the stream, builds the app into a build folder of the stream’s own (outside the working folder), installs and launches it, and prints `MERGETRAY_PREVIEW_SIMULATOR=` with the simulator’s ID. Its teardown deletes that simulator and build folder. You need Xcode with an iOS simulator runtime. No Apple Developer account is needed.

Choose **Start** and follow the build with **Show output**. Once the app launches, click the screen to tap, drag to swipe, hold to long-press, and type to type. The side button locks the screen, and **Home** in the toolbar goes home. Tapping and typing need [AXe](https://github.com/cameroncooke/AXe): install it with `brew install cameroncooke/axe/axe`. Until then, Design shows the screen and says how to install it. The screen updates a few times a second while Design is showing.

Each running simulator uses a few GB of memory, and a stream’s build folder can grow to several GB. Choose **Shutdown** when you’re done with it.

## Look around on the canvas

Design shows the page on a canvas, so you can step back from it. Drag with the hand or scroll to move around, and pinch to zoom. You can also hold Z and click to zoom in, or hold Z and Option to zoom out. The zoom percentage opens a menu where you can pick a zoom or type one. **Fit selection** (⇧2) there zooms to the selected element. Turn on **Zoom to selection** there to have each element you select with Inspect, on the page or in Layers, glide into view between the panels, at most 200%. You can still zoom and move freely until you select something else. The setting is kept. **Viewport** shows one screen of the page, **Full frame** shows its whole height, and the device buttons sit beside it. The menu next to them has sizes for that device. On desktop, **Responsive** makes the page as wide as the room between the side panels, at 100%, and it reflows as a panel opens or closes or the window resizes. With the viewport it stays put and scrolling scrolls the page; with the full frame it shows the whole page at that width, to move around and zoom like any other. Other sizes keep their own width, centered between the panels. With the full frame, sizes are only widths. Design starts on Responsive. After that, each stream keeps the size and zoom you left it at, even after you quit the app.

The tool menu has **Inspect** (V), which outlines the element under your mouse and selects it when you click, **Hand** (H), which moves the canvas, and **Navigate** (N), which uses the page. Design starts on Navigate. Outlines and selection are Inspect's: with Navigate or the hand, nothing is outlined or selected, and switching to either clears the selection. With the hand, you can also double-click the page to navigate it. With Inspect, hold Shift to use the page, such as to click a link or open a menu, and let go to inspect again. In **Viewport**, hold Shift and scroll to scroll the page with any tool. Press Esc to go back to the tool you had, or to Hand if you started on Navigate. Drag the canvas’s controls to another edge if they’re in the way.

With Inspect, the left panel has three sections, each of which folds away: **Screens**, **Design system** and **Layers**. Both side panels are open when Design starts. **Tools** (the wrench at the end of the canvas’s controls) hides or shows them both, and they stay as you leave them whatever tool you use or select. With nothing selected, the properties panel shows the page under **Screen**: its title (as Screens names it), its route, and, in a Next.js app, the file the route comes from. That file opens in Code when the stream has changed it. Choose a component there to show it in a frame of its own in place of the page, with its props at the top of the properties. **Screens** lists up to 30 routes you’ve opened on the canvas since the app started (a new one drops the oldest), each by its page’s title (or, when it has no title that tells it apart, by a name from its path, such as Home for `/` or Billing for `/settings/billing`), with its path on hover, and under the name when two screens share one; choose one to open it, or to go back from a component. **Design system** lists the components your repository describes in a `.mergetray/` folder, which its dev server shares at `/mergetray/library.json`; each is shown from its own page at `/mergetray/<component>/<example>`. Without one, the section starts open and says what MergeTray found in the repository itself, with no agent: the components it has (for React, Next.js, Vue, Svelte, Angular and SwiftUI), or none. Choose **Build component library** to have an agent in the stream turn those components into a visual design system in `.mergetray/`, with an example beside each one, or, when it found none, **Get started** to have it write a starter set for the stack first. While it works, the section says what it's doing and how many components are in, and the list fills in as it goes: each component shows as soon as its file is written, warming up until the page's server has it, then ready to open. **View session** opens the agent's session; if it fails, you'll see why, with **Retry**. When it's done, MergeTray restarts the stream's server and the list is complete. Its changes are ones you review in Code. While a component is open, the Dark / Light switch at the far right of the canvas’s controls shows it in either mode, using the component’s own tokens, and the canvas around it follows; the page and the rest of MergeTray keep your Mac’s setting. Its **Properties** list each prop it has, and under **Preview** you choose values to see the component in its frame with them (a few short options side by side, more in a menu, on/off as a switch, text in a field); **Reset** goes back to the defaults. The example page applies them from its address, as the agent sets it up. It’s an early preview: adding props isn’t there yet, and style changes to a component aren’t written anywhere.

Once you select an element, **Layers** shows the page's elements, with the selected one highlighted. Point at a row to outline that element on the page, or click it to select it. The arrow keys move through the list, and Option-click on an arrow opens everything inside. Point at a row to show its lock and eye at the right end: hide an element to see the page without it, or lock it so clicks on the canvas pass through to what's behind. Neither is a change to your code, and both last until the page reloads. Drag its right edge to resize it. Press Esc to clear the selection. Layers stays open and asks you to select an element; only **Tools** hides it.

The **property inspector** opens on the right at the same time. It shows the element's position, layout, spacing, colors, borders, shadows, and text, and **All CSS** at the end lists everything else. Change a value and the page shows it right away. When a layout change, such as direction, gap, or padding, makes an element's contents stick out, the element grows to fit them. A width or height you set yourself stays as it is. If contents still stick out, a dashed outline shows how far they stick out, and **Fit height** or **Fit width** makes room for them. Point at the margin or padding under **Spacing** to see it on the page. It stays lit while you edit it. Drag a field's letter or icon sideways to slide its number. Selecting text puts its content and typography first. What you've changed turns blue, with an arrow to put it back, and **Reset** puts back everything on that element.

## Write the changes to your code

Style changes are written to the stream's working folder as you make them. MergeTray finds the CSS rule that sets the value and changes it there, or adds the value to the rule that's most about the element. It writes the shortest form that means the same, such as `padding: 12px 0`. The edit is typed into **Code** as you make it, like any other uncommitted change.

A dim value is one no CSS rule sets. Select a value and press Delete to take it out of the code. Typing `0` writes a real 0. If the rule also styles other elements, the property inspector says how many. Press ⌘Z to undo a change and ⇧⌘Z to redo it; the code follows. **Reset** puts the original code back, also after the page or MergeTray restarts. It goes back no further than the last commit.

In the layers, a solid dot marks an element with a change. Everything it’s inside has a lighter dot, so you can open the layers down to it.

MergeTray writes plain CSS files in the stream's working folder, for pages served from your Mac. It tells you when a change is only on the page, such as edited words, inline styles, generated CSS, or a value that only a rule for many elements sets. Reloading the page clears those. While an agent is working in the same folder, wait for it to finish first.

Some sites don’t allow being shown inside another page. MergeTray handles this for `http://` pages on your Mac by loading them through another local port, so the page starts without anything it saved in local storage, though cookies still work. Other sites that don’t allow it won’t load on the canvas.

## Set the servers for a repository

Under **Settings → Repositories**, open the repository and find **Servers**. Each row is one server: a **Name**, the **Command** that starts it, an optional **Teardown**, and an optional **URL** for a server that doesn’t print its address. Choose **Add server** for another one, then **Save servers**. Commands run in the stream’s working folder with `MERGETRAY_STREAM_ID`, `MERGETRAY_BRANCH`, and `MERGETRAY_SERVER` (the server’s name) set. Give servers ports that don’t collide with each other or with other streams.

For a foreground server, leave **Teardown** empty. If startup creates containers, give the teardown a way to stop just this stream’s containers, such as a Compose project named with `MERGETRAY_STREAM_ID`.

To have an agent work out the servers again, choose **Rediscover**. It opens a new stream where the agent looks, and you approve what it finds. Until you do, the current servers still start in every stream. A server keeps its place when the agent keeps its name.

## Stop a server

Choose **Shutdown** when you’re done. It stops the server you’re looking at and runs its teardown. Archiving the stream stops all of its servers. If cleanup fails, read the output under the server’s resources, correct the stream’s teardown command if needed, and choose **Teardown** there. Other servers aren’t affected.
