---
title: Why streams?
description: How a stream keeps one piece of work together across agent sessions, reviews, and follow-up.
sidebar:
  order: 0
---

When you ask “Where are we on the sign-in fix?”, you want to know whether someone found the cause, whether the fix passed review, and whether it worked after deployment. The answer might span several agent conversations. In MergeTray, the **stream** is the piece of work those conversations belong to.

You might start the stream with a report that people are getting signed out. One agent session investigates and records what it found. Later, another session uses those findings to make the fix. A reviewer spots a case the fix missed, and the work goes through another round of changes. After the release, an automated check can look for the original error. Each step answers part of the same question.

Organizing by session would make you remember which chat held the diagnosis, which one made the change, and where to look for the outcome. A stream gives you and the agents a shared place to return to. Its context doc can carry the goal, decisions, and criteria for calling the work done. A new session can pick up from there, and you can follow the work through review and deployment even after the original chat ends.
