---
title: Build previews
description: Start a stream’s web preview, inspect its output, and stop its resources.
sidebar:
  order: 4
---

Open **Build & Preview** in the stream and choose **Start**. MergeTray runs the repository’s preview command in the stream’s working folder. If the command hasn’t been set, an agent looks for one. Choose **Show session** to follow setup. When setup finds a command, the preview starts.

Build & Preview keeps your layout by default. To give the tools more room by temporarily hiding the sidebar, turn on **Expand Build & Preview** under **Settings → General → Alpha**. Your layout comes back when Build & Preview is no longer showing.

Drag a tool tab along the strip to reorder it. Drop it near a panel edge to split the panel, or drop it on another tab strip to move it into that group. Drag the divider to resize the panels. For example, drop **Code** to the right of **Sessions** to see your changes and the conversation side by side. The **View** menu lists open and hidden panels. Select an open panel to go to its tab, or select a hidden panel to bring it back. The menu also has keyboard-accessible commands for arranging the selected panel.

Each tab has a **⋮** button: always on the selected tab, and on the others when you hover. It opens **Hide panel** and **Undock**. **Undock** moves the panel into a window of its own, which you can put anywhere, including on another display. An undocked window has a full dock of its own: drag tabs within it to split and group them, as in the main window. Drag a tab out of any window and let go over another to move it there, beside a panel or into its tabs, or over the desktop to undock it there. Choose **Dock** from the same button, or close the window, to put its panels back.

Every stream uses the same tool layout, remembered on this device, including tab order, pane sizes, and closed tools. Rearranging the tools in one stream changes them in all of them, and your arrangement comes back when you restart MergeTray.

To keep a layout to come back to, arrange the tools and choose **View → Save layout as default**. Choose **View → Reset layout** to return every stream to the default, or to the built-in layout if you haven’t saved one. Resetting also docks any undocked panels back into the main window. The default is kept on this device. If a layout includes a tool MergeTray no longer has, streams open with the rest of the layout.

## Open the page

MergeTray uses the configured preview URL or looks for an address in the server’s output. If the page hasn’t appeared, choose **Show output** and check whether the server started and which address it printed. Choose **Open detected URL** when offered, or enter an HTTP or HTTPS URL in **Address**. You can also enter an address for a server you already have running.

## Set the command for a repository

Under **Settings → Repositories**, enter the project’s **Preview command**. Supply a **Preview URL** if the server doesn’t print its address. For a foreground server, leave **Preview teardown command** empty. If startup creates containers, give the teardown command a way to stop just this stream’s containers, such as a Compose project named with `MERGETRAY_STREAM_ID`. Choose **Save commands**.

## Stop the preview

Choose **Teardown** when you’re done. It stops the preview process and runs the configured cleanup command. Archiving the stream also runs cleanup. If cleanup fails, read the output under **Preview resources**, correct the stream’s teardown command if needed, and choose **Teardown** again.
