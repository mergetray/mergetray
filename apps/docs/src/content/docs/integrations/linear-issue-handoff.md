---
title: Linear issue handoff
description: Open a Linear issue as a stream draft and choose where to work on it.
sidebar:
  order: 2
---

In the Linear desktop app, open **Settings → Account → Code & reviews → Configure coding tools** and enable **Custom script**. This lets you send an issue’s prompt to the installed MergeTray app and review it before creating a stream.

## Configure the script

Open or create `~/.linear/coding-tools.json`. Add the following `openIssue` entry inside the top-level object, preserving any other entries. The path assumes MergeTray is installed in Applications. Replace `acme` with the workspace name from your Linear issue URL. Leave `{{issue.identifier}}` for Linear to fill in.

```json
{
  "openIssue": {
    "path": "/Applications/MergeTray.app/Contents/MacOS/mergetray",
    "args": [
      "linear-handoff",
      "--issue-url",
      "https://linear.app/acme/issue/{{issue.identifier}}"
    ],
    "env": ["LINEAR_ISSUE_IDENTIFIER", "LINEAR_PROMPT", "LINEAR_WORK_DIR"]
  }
}
```

## Open an issue

On the issue, choose **Work on issue → Custom script**. MergeTray opens a draft with the issue identifier and the prompt Linear supplied. Check the title, context, and repository, then choose **Create stream**. You can start an agent when you’re ready.

MergeTray selects a registered repository when Linear’s working directory is its clone or a folder inside it. If the draft has no repository selected, pick one yourself. The context contains a snapshot from the handoff. Follow the issue link to check for later changes in Linear.
