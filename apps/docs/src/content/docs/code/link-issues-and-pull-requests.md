---
title: Link issues and pull requests
description: Attach GitHub issues and an existing pull request to the stream that owns the work.
sidebar:
  order: 5
---

Open **Context** in the stream, paste a GitHub issue URL into the issue field, and choose **Link**. You can also enter `owner/repo#123`. Use just `#123` when the issue belongs to the stream’s repository, if that repository is on GitHub.

If work hasn’t started, linking the first issue also switches the stream to the issue’s repository when you’ve added it to MergeTray. Check **Repository** under the title; you can still change it there before work starts.

Linking an issue or a pull request to an **Issue** stream changes its **Type** to **Delivery**, since the stream now has work to ship. You can change the type back after linking an issue, but not while the stream has a pull request.

## Link another issue

Choose **+ Link another issue** when the work addresses several issues. Select a linked issue to read its context, or choose **Open** to see the original in its tracker. If you linked the wrong issue, choose **Unlink** beside its title to remove the association from this stream.

## Attach an existing pull request

Open **Pull Request** in a stream assigned to the pull request’s GitHub repository. Choose **Link pull request**, enter its number, and select **Link**. Check the repository before entering the number since different repositories can have a pull request with the same number.

A pull request belongs to one stream at a time. Linking one already attached elsewhere moves it to this stream. To undo that move, open the original stream and link the number there again. To work on the linked changes locally, choose **Check out** when the stream offers it. To publish new work, [create a pull request](/docs/code/open-review-and-merge-pull-requests/).
