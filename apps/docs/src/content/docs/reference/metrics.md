---
title: Metrics
description: See what could run by itself, your Hands-off score, and stream, pull request, and agent usage totals for a selected period.
sidebar:
  order: 4
---

Open **Metrics** and choose **Today**, **7 days**, **30 days**, **90 days**, or **Year**. Start with the question you want to answer. To see how quickly work finished, read **Time to finish**, the median time from a stream’s start to completion. A dash means there’s no median for that period. The change beside a summary figure compares it with the preceding period.

## Hand over what you keep doing

**Could run by itself** lists what you kept doing by hand over the last 30 days, whichever period you choose.

| Suggestion | When it appears | What its button does |
| --- | --- | --- |
| A workflow step you start yourself | You started it in at least 5 streams and skipped it in fewer than 1 in 10 | **Make automatic** has it start on its own in new streams |
| A command you always approve | You approved it at least 10 times across 3 sessions and never declined | **Approval settings** opens your agents’ settings |

Before a step becomes automatic, MergeTray lists everything that will change. If the repository uses the Manual workflow, new streams may switch to Semi-automatic, which starts other steps too. Otherwise the workflow itself changes, in every repository that uses it. Claude Code and Pi can’t run your repository’s checks in steps that start on their own.

Only test, lint, build, and read-only commands are suggested. An approval setting covers far more than one command, so read what a level allows before you change it. MergeTray never suggests handing over planning, or opening, pushing, or merging a pull request.

**Dismiss** hides a suggestion for good.

## Read your Hands-off score

The **Hands-off score** is the share of workflow steps that ran on their own, out of those that could have, from 0 to 100.

- Each agent step counts once per stream, by how it first started.
- A step that started on its own counts only if it succeeded.
- A step you started counts only once you’d done it often enough for a suggestion. Dismissing the suggestion takes that step out of the score.
- Prompting, exploring, reviewing, declining, and approving never count.

With fewer than five steps to count, you’ll see **Mostly hands-on work** and no score. Accepting a suggestion raises the score from then on, not for past work.

| Cut | Score |
| --- | ---: |
| Shank | 0–19 |
| Chuck | 20–39 |
| Sirloin | 40–59 |
| Ribeye | 60–79 |
| Wagyu | 80 and up |

Within Wagyu, 80 to 100 maps to a **BMS** level from 1 to 12. BMS 8 and up, a score of 93 or more, is **A5**.

Days start at midnight in your current time zone, so days before a clock change are an hour off.

## Read the output counts

**Streams finished** counts finished work and shows finished synced pull requests separately when present. **Pull requests merged** counts merges. A stream can finish without a merge, so use the figure that matches the work you’re tracking. Use the **Output** chart to see when those completions happened.

## Read agent time and usage

**Time with an agent running** measures the share of elapsed time with at least one turn running, including waits. Two simultaneous turns cover the same hour only once. Today’s bar uses the time that’s actually elapsed. Hover over a bar or focus it to read the percentage. **Agent time** shows time spent working on turns.

Under **Models**, switch between **Provider** and **Model** to see how usage breaks down. **Tokens** combines input and output, with cached input shown as a share of input. If the page gives a start date for token counts, sessions before that date have no recorded counts. Choose a shorter period to compare usage with consistent coverage.
