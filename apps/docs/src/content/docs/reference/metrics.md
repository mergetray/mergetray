---
title: Metrics
description: Read stream, pull request, and agent usage totals for a selected period.
sidebar:
  order: 4
---

Open **Metrics** and choose **Last 7 days**, **Last 30 days**, **Last 90 days**, or **Last 365 days**. Each period ends today. Start with the question you want to answer. To see how quickly work finished, read **Time to finish**, the median time from a stream’s start to completion. A dash means there’s no median for that period. The change beside a summary figure compares it with the previous period: the same length of time just before it, so **Last 30 days** compares with the 30 days before that.

## Read the output counts

**Streams finished** counts finished work and shows finished synced pull requests separately when present. **Pull requests merged** counts merges, and **Time to merge** is the median time from a pull request joining MergeTray to its merge. A stream can finish without a merge, so use the figure that matches the work you’re tracking. Use the **Output** chart to see when those completions happened.

## Read the charts

Choose how every chart divides the period beside it: **By day**, **By week**, **By month** (from **Last 90 days**), or **By quarter** (for **Last 365 days**). Until you choose, periods up to 30 days show days and longer ones show weeks. **Last 7 days** always shows days. Weeks, months and quarters reach back to a whole first week, month or quarter, so the charts can start a little before the period does. Summary figures, legend totals and comparisons still cover only the period's days, so changing how charts divide it doesn't change them.

Use the line and bar buttons in a chart’s header to draw it either way. Metrics remembers your choice for each chart. Each chart’s legend shows every series’ total for the period. Clear a series’ checkbox to hide it, and the scale adjusts to what’s left. Hover over the chart to see one period, such as a day or a month, with every series’ value. You can also tab to the chart and move between periods with the arrow keys, or jump to the first or last with Home and End.

## Read agent time and usage

**Time with an agent running** measures the share of elapsed time with at least one turn running, including waits. Two simultaneous turns cover the same hour only once. Today’s point uses only the time that has elapsed so far. **Agent time** shows time spent working on turns.

In **Models**, switch between **Provider** and **Model** to see how usage breaks down. Its chart stacks each provider’s or model’s tokens over time, with the smallest on top of each bar, and its legend shows each one’s total. Hover over one in the legend to move it to the bottom of every bar, so you can compare its heights. **Tokens** combines input and output, with cached input shown as a share of input. If the page gives a start date for token counts, sessions before that date have no recorded counts. Choose a shorter period to compare usage with consistent coverage.
