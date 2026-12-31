---
title: Appearance and notifications
description: Choose a theme and color palette, give Dingus a new look, and control when MergeTray alerts you.
sidebar:
  order: 1
---

Open **Settings → General**. Under **Appearance**, choose **System** to follow your Mac’s light or dark appearance, or select **Light** or **Dark** to keep one theme. Each change saves when you select it.

## Make status colors easier to distinguish

Under **Color vision**, choose **Red-green safe (protanopia, deuteranopia)** if red and green indicators are difficult to tell apart. Return to **Standard** to restore the original palette.

## Give Dingus a new look

Open **Settings → Dingus** and find **Look**. Select **New skin**, describe what you want (“a calm floating orb that pulses while it thinks and flares orange when it needs me”), and select **Make skin**. Your default agent writes the skin, which can take a few minutes. MergeTray then tries it out in every mood: resting, thinking, calling for you, pointed at, clicked, at sidebar size, and with reduced motion. If a version fails, the agent gets one try to fix it before you see anything. If it still fails, MergeTray lists the problems; select **Fix it** to try again.

A skin can't follow your cursor or draw outside its own space, such as a backdrop. If you ask for something like that, the agent builds the closest thing it can, and the maker lists what it left out and what it did instead.

A working skin is shown side by side in each mood, with the still picture used while it loads. To adjust it, type a change such as “make calling louder” and select **Change**. Then name it and select **Save and use**, or **Save** to keep it for later.

Each saved skin has **Use**, and a menu with **Refine**, **Rename**, **Export**, and **Delete**. **Export** saves the skin as a file you can share, and **Import** adds a skin from a file after trying it out. Skins stay on this Mac. To go back to the original, select **Use** beside **Wizard**.

Skins run in a sandbox with no network, files, or access to MergeTray. If a skin stops working, Dingus goes back to the wizard and **Look** tells you what went wrong.

## Choose when to hear from a stream

Under **Notifications**, turn on **Show notifications** for a macOS alert when a stream starts to need you. Unread output alone doesn't alert you; it only makes the stream bold. Select **Play a sound** if you also want a chime. Leave **Notify while MergeTray is focused** off if you only want alerts while working elsewhere.

The first time notifications are on, macOS asks whether MergeTray may send them. Select **Allow**.

## When notifications don't show up

Under **Notifications**, MergeTray says when macOS won't show its alerts: permission was never given or was turned off, banners are set to **None**, sounds are off, or the last notification failed. Select **Open System Settings** to fix it on MergeTray's page in **System Settings → Notifications**, then come back. Select **Send a test notification** to check right away.

If the test says it was sent but no banner appeared, check whether a Focus mode is on. Failures are also written to `~/Library/Logs/MergeTray/MergeTray.log`.

If you expected a banner for a stream, check whether it newly entered **Needs you** and whether MergeTray was focused at the time. To find streams already waiting for you, press **⌘J**. [Readiness, attention, and snoozing](/docs/streams/readiness-attention-and-snoozing/)
