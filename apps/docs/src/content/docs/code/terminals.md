---
title: Terminals
description: Run commands in a stream’s working folder and find a shell you left running.
sidebar:
  order: 2
---

Select **Terminal** in the stream footer. A shell opens below the sessions in the stream’s working folder. Run `pwd` to see its path. In a repository, `git status` shows the branch and any edits your next command will act on.

## Keep a command running

Choose **New** (**+**) in the terminal header if you need a prompt while a command is still running. Each tab has its own shell in the same working folder. For example, leave a development server running in one tab and run tests in another.

**Hide terminal** puts the dock away and leaves the shell running. Choose **Terminal** in the footer to bring it back. If you’ve switched streams, open **Settings → Terminals** and choose **Open terminal** beside the shell you want to go to its stream, then choose **Terminal** in the footer.

On a stream hosted on another Mac, opening a terminal takes it over from any other view; the previous view shows **Open on `<device>`** with **Take it back** to reclaim it. [Remote access](/docs/integrations/remote-access/)

## Stop a command or end a shell

Press **Ctrl+C** in the shell to interrupt a foreground command and return to its prompt. Choose **End terminal** on the tab to end the shell itself. If worktree cleanup reports a running terminal, return to it and finish any work before closing it.
