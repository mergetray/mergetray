---
title: Configure tasks and results
description: Give an agent a task and pass its answer to the next workflow step.
sidebar:
  order: 4
---

Add an **Agent task** when a step needs someone to inspect, write, or reason about something. Select the node and describe the result you want. A written answer is enough for a person to read. Use a **Structured result** when another step needs to make a decision from it.

Choose an explicit **Agent** on an ordinary task (Flow node, state action, or shared node) to set its **Approval** level. **Agent default** uses the provider’s configured approval level from **Settings → Agents** for fresh sessions and keeps the current level when continuing.

## Choose instructions and a session

Choose a **Task purpose** to associate the session with a stream action, such as reviewing a pull request. Use **Custom task** for other work. On a new node, fill in **Instructions** for whichever purpose you choose. A node already linked to a saved task uses that task’s instructions.

Name the input and the evidence the agent should return. For the test-instructions example, ask for each command and the repository file that documents it. The inspector shows the variables available at this step. Write `{{issue_url}}`, for example, only if an earlier step provides it.

Choose an installed **Agent** and a **Session**. **Default agent** uses the choice in **Settings → Agents** when the workflow run is queued, with that agent's default model. To choose a model or effort, choose the agent too. Start a fresh session for an independent task or a structured result. To reuse a specific step's conversation deterministically, pick **Same session as …** (for example, Planning or Build) or **Same session across rounds** for a step in a loop; if that step has no compatible live session yet, MergeTray starts a fresh one. Continuing the latest session is also available for routines when an earlier turn contains context the task needs. Reusing a session requires compatible permissions. A continued session of a different agent keeps its own model. For person-started rule actions, the inspector also offers repository **Task sessions** settings. For a Codex task that only reads information, see [Choose agents, models, and permissions](/docs/agents/choose-agents-models-and-permissions/).

## Share an agent node

Open **Automate → Nodes** to see shared agent nodes and the workflows that use them. Choose **New node → Agent** to write a task once. In the workflow editor, choose **Use a shared node** to add it to the canvas.

Edit the shared node to change the instructions for its linked steps. To use a different agent, model, effort, or approval level in one step, override that setting in the step. Choose **Make a workflow-only copy** if you want to edit its instructions independently.

For attached workflows that are turned on, editing a shared node updates the live workflow for new streams. A stream already using the previous version keeps it until you update it in the stream’s workflow picker.

## Return a value a branch can use

For a triggered workflow or routine, select **Codex**, **Claude Code**, or **Antigravity** as the agent and choose **Start a fresh session**. Pi supports plain-text task results only. Then open **Advanced** and turn on **Structured result**. The default **Result schema** asks for a required boolean named `ok`. In the instructions, define exactly what it means: “Set ok to true if you found a documented test command. Otherwise set it to false.” A matching answer looks like this:

```json
{ "ok": true }
```

The required top-level keys appear under **Provides**. Connect the task’s **Finished** output to a **Branch**. Add a path that checks whether `ok` **is** `true`; send **Otherwise** to an end marked **Needs attention**. A valid `false` is a result you can act on. If the task fails, its result fields are unavailable. Handle that separately with its **Failed** output.

A later step can use a variable only when it is available on every path into that step. If validation flags an unknown variable, trace each incoming connection, especially failure paths. [Connect workflow steps](/docs/workflows/connect-workflow-steps/)
