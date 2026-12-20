import { useMutation } from "@tanstack/react-query";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import mergeTrayIcon from "../../src-tauri/icons/icon.png";
import { apiErrorOf, backend } from "../api";
import { useDispatch, useRunningSetupTerminals, useSettings } from "../api/queries";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { TerminalId } from "../bindings/TerminalId";
import type { ToolPaths } from "../bindings/ToolPaths";
import { agentPath } from "../lib/agentPreference";
import { AGENTS, type Agent } from "../lib/sessionProviders";
import { AGENT_SPOOFS } from "../lib/agentSpoof";
import { repositoryLabel } from "../lib/repository";
import { welcomeSteps, type StepState } from "../lib/welcomeSteps";
import { useSetupTools } from "../lib/useSetupTools";
import { Button } from "./Button";
import { ArrowRightIcon, CheckIcon, FolderIcon, MergeTrayIcon, PlusIcon } from "./Icons";
import { ErrorNotice } from "./ErrorNotice";
import { SegmentedControl } from "./SegmentedControl";
import { TerminalView, terminalSize } from "./TerminalView";

interface WelcomeProps {
  repositories: RepositoryView[];
  onRegisterRepository: (initialPath?: string) => void;
  onNewStream: () => void;
  creatingStream?: boolean;
}

/** First run, until the first stream: connect an agent, add a repository, create a stream. */
export function Welcome({
  repositories,
  onRegisterRepository,
  onNewStream,
  creatingStream = false,
}: WelcomeProps) {
  const { tools, error, refetch, canSpoof, spoof, setSpoof } = useSetupTools();
  const [agentStep, repositoryStep, streamStep] = welcomeSteps({
    agent: tools !== undefined && AGENTS.some((agent) => agentPath(tools, agent.id) !== null),
    repositories: repositories.length,
  });
  const streamBlockedBy =
    agentStep !== "done"
      ? "Connect a coding agent first."
      : repositoryStep !== "done"
        ? "Add a repository first."
        : null;
  const only = repositories.length === 1 ? repositories[0]?.repository : undefined;
  const chooseFolder = useMutation({
    mutationFn: () => backend.pickFolder(),
    onSuccess: (selected) => {
      if (selected !== null) onRegisterRepository(selected);
    },
  });
  const pickRepository = () => {
    chooseFolder.mutate();
  };

  return (
    <div className="welcome">
      <div className="welcome-stage">
        <header className="welcome-hero">
          <img className="welcome-mark" src={mergeTrayIcon} alt="" />
          <h1>Welcome to MergeTray</h1>
          <p>Connect an agent, add a repository, and start your first stream.</p>
        </header>

        <Step number={1} state={agentStep} id="welcome-agents" title="Connect a coding agent">
          <p className="welcome-step-note">Coding agents run your sessions and automations.</p>
          {error !== null && <ErrorNotice error={apiErrorOf(error)} />}
          {tools ? (
            <AgentCards tools={tools} onCheck={refetch} />
          ) : (
            <div className="welcome-cards" aria-busy="true">
              {AGENTS.map((agent) => (
                <div key={agent.id} className="welcome-card welcome-card-loading" />
              ))}
            </div>
          )}
        </Step>

        <Step number={2} state={repositoryStep} id="welcome-repository" title="Add a repository">
          {chooseFolder.isError && (
            <ErrorNotice
              error={apiErrorOf(chooseFolder.error)}
              action={{
                label: "Enter path manually",
                onClick: () => {
                  chooseFolder.reset();
                  onRegisterRepository();
                },
              }}
            />
          )}
          {repositories.length === 0 ? (
            <StepCard
              icon={<FolderIcon />}
              title="Local repository"
              detail="Choose a local Git repository on this Mac."
              action="Choose a folder"
              loading={chooseFolder.isPending}
              blockedBy={agentStep === "done" ? null : "Connect a coding agent first."}
              onClick={pickRepository}
            />
          ) : (
            <StepCard
              icon={<FolderIcon />}
              title={
                only === undefined
                  ? `${String(repositories.length)} repositories`
                  : repositoryLabel(only)
              }
              detail={
                only === undefined
                  ? repositories.map(({ repository }) => repositoryLabel(repository)).join(", ")
                  : only.clonePath
              }
              action="Add another"
              actionIcon={<PlusIcon />}
              loading={chooseFolder.isPending}
              blockedBy={agentStep === "done" ? null : "Connect a coding agent first."}
              onClick={pickRepository}
            />
          )}
        </Step>

        <Step number={3} state={streamStep} id="welcome-stream" title="Create your first stream">
          <StepCard
            icon={<MergeTrayIcon />}
            title="First stream"
            detail="Opens a new stream to name the work, write context, or link a GitHub issue."
            action="New stream"
            blockedBy={streamBlockedBy}
            onClick={onNewStream}
            loading={creatingStream}
          />
        </Step>
      </div>

      {canSpoof && (
        <div className="welcome-spoof">
          <span>Preview agents</span>
          <SegmentedControl
            label="Preview which agents are installed"
            size="micro"
            value={spoof}
            options={AGENT_SPOOFS}
            onChange={(next) => {
              setSpoof(next);
            }}
          />
        </div>
      )}
    </div>
  );
}

function Step({
  number,
  state,
  id,
  title,
  children,
}: {
  number: number;
  state: StepState;
  id: string;
  title: string;
  children: ReactNode;
}) {
  return (
    <section className="welcome-step" data-state={state} aria-labelledby={id}>
      <div className="welcome-step-heading">
        <span className="welcome-step-number" aria-hidden="true">
          {state === "done" ? <CheckIcon /> : number}
        </span>
        <h2 id={id}>
          {title}
          {state === "done" && <span className="sr-only"> (done)</span>}
        </h2>
      </div>
      <div className="welcome-step-body">{children}</div>
    </section>
  );
}

/** `onCheck` looks for the agents again, while one may be installing. */
function AgentCards({ tools, onCheck }: { tools: ToolPaths; onCheck: () => void }) {
  const settings = useSettings();
  const save = useDispatch(undefined, { errorNotice: "global" });
  const selected = settings.data?.defaultAgent ?? "codex";
  return (
    <div className="welcome-cards" role="radiogroup" aria-label="Agent for new sessions">
      {AGENTS.map((agent) => (
        <AgentCard
          key={agent.id}
          agent={agent}
          installed={agentPath(tools, agent.id) !== null}
          selected={selected === agent.id}
          onSelect={() => {
            if (settings.data && !save.isPending) {
              save.mutate({
                type: "set_agent_preference",
                preference: { type: "default_agent", provider: agent.id },
              });
            }
          }}
          onCheck={onCheck}
        />
      ))}
    </div>
  );
}

/** A setup terminal shown in an agent's card: running, or ended. */
interface Setup {
  terminalId: TerminalId;
  ended: boolean;
}

/** How often to look for the agent while its setup terminal runs. */
const INSTALL_CHECK_MS = 3000;
/** The setup terminal's height, from `.welcome-setup .terminal-view` in styles.css. */
const SETUP_TERMINAL_HEIGHT = 240;

function AgentCard({
  agent,
  installed,
  selected,
  onSelect,
  onCheck,
}: {
  agent: Agent;
  installed: boolean;
  selected: boolean;
  onSelect: () => void;
  onCheck: () => void;
}) {
  const dispatch = useDispatch();
  const closeOnLeave = useDispatch(undefined, { errorNotice: "global" });
  const card = useRef<HTMLElement>(null);
  const closeMutation = useRef(closeOnLeave.mutate);
  const [setup, setSetup] = useState<Setup | null>(null);
  const settingUp = setup !== null && !setup.ended;
  const runningSetups = useRunningSetupTerminals();
  // The shell this card has seen running, so its absence later means it ended.
  const seenRunning = useRef<TerminalId | null>(null);
  // Read by effects, so a new callback doesn't restart them.
  const running = useRef<TerminalId | null>(null);
  const check = useRef(onCheck);
  useLayoutEffect(() => {
    running.current = setup !== null && !setup.ended ? setup.terminalId : null;
    check.current = onCheck;
    closeMutation.current = closeOnLeave.mutate;
  });
  // Leaving the welcome screen closes a setup shell that's still running.
  useEffect(
    () => () => {
      if (running.current !== null)
        closeMutation.current({ type: "close_setup_terminal", terminalId: running.current });
    },
    [],
  );
  // The core reports a shell that ended, even if the terminal view missed it.
  useEffect(() => {
    if (setup === null || setup.ended || runningSetups.data === undefined) return;
    if (runningSetups.data.includes(setup.terminalId)) {
      seenRunning.current = setup.terminalId;
    } else if (seenRunning.current === setup.terminalId) {
      setSetup((current) => current && { ...current, ended: true });
      check.current();
    }
  }, [setup, runningSetups.data]);
  // The agent counts as installed as soon as it's found, with no restart.
  useEffect(() => {
    if (!settingUp || installed) return;
    const timer = setInterval(() => {
      check.current();
    }, INSTALL_CHECK_MS);
    return () => {
      clearInterval(timer);
    };
  }, [settingUp, installed]);

  const install = () => {
    // Start the shell at the panel's size: zsh pads its first prompt to it.
    const element = card.current;
    const style = element && getComputedStyle(element);
    const width =
      element && style
        ? element.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
        : 600;
    dispatch.mutate(
      {
        type: "open_setup_terminal",
        agent: agent.id,
        ...terminalSize(width, SETUP_TERMINAL_HEIGHT),
      },
      {
        onSuccess: (outcome) => {
          if (outcome.type === "setup_terminal_opened")
            setSetup({ terminalId: outcome.terminalId, ended: false });
        },
      },
    );
  };
  const close = () => {
    if (setup !== null && !setup.ended)
      dispatch.mutate({ type: "close_setup_terminal", terminalId: setup.terminalId });
    setSetup(null);
  };

  return (
    <article
      ref={card}
      className="welcome-card"
      data-ready={installed}
      data-selected={selected}
      aria-label={agent.name}
    >
      <span className="welcome-card-icon">
        <agent.icon />
      </span>
      <div className="welcome-card-body">
        <h3>{agent.name}</h3>
        <p>{agent.subscription}</p>
      </div>
      <div className="welcome-card-side">
        {installed ? (
          <span className="agent-card-status">Installed</span>
        ) : selected ? (
          <span className="text-[var(--text-muted)]">Not installed</span>
        ) : null}
        {(installed || selected) && (
          <button
            type="button"
            role="radio"
            aria-checked={selected}
            className="agent-card-choice"
            disabled={!installed}
            onClick={onSelect}
          >
            <span className="agent-radio" aria-hidden="true" />
            {selected ? "Default agent" : "Make default"}
          </button>
        )}
        {!installed &&
          (setup === null ? (
            <Button
              loading={dispatch.isPending}
              iconRight={<ArrowRightIcon />}
              disabled={dispatch.isPending}
              onClick={install}
            >
              Install via terminal
            </Button>
          ) : (
            <Button onClick={close}>Close</Button>
          ))}
      </div>
      {dispatch.isError && (
        <div className="welcome-setup">
          <ErrorNotice error={apiErrorOf(dispatch.error)} />
        </div>
      )}
      {setup !== null && (
        <div className="welcome-setup">
          <p className="welcome-setup-hint">
            {installed ? (
              <>
                {agent.name} is installed.
                {!setup.ended && (
                  <>
                    {" "}
                    Run <code>{agent.command}</code> to sign in.
                  </>
                )}{" "}
                <Button variant="link" onClick={close}>
                  Close terminal
                </Button>
              </>
            ) : setup.ended ? (
              <>The shell ended before {agent.name} was installed.</>
            ) : (
              <>
                Press Return to run the official installer.{" "}
                <Button variant="link" onClick={() => void backend.openUrl(agent.setupUrl)}>
                  Install guide
                </Button>
              </>
            )}
          </p>
          <TerminalView
            terminalId={setup.terminalId}
            interactive={!setup.ended}
            onExit={() => {
              setSetup((current) => current && { ...current, ended: true });
              check.current();
            }}
          />
        </div>
      )}
    </article>
  );
}

/** A step's card: what it is, and one button that's disabled until the step before is done. */
function StepCard({
  icon,
  title,
  detail,
  action,
  actionIcon = <ArrowRightIcon />,
  loading = false,
  blockedBy,
  onClick,
}: {
  icon: ReactNode;
  title: string;
  detail: string;
  action: string;
  actionIcon?: ReactNode;
  loading?: boolean;
  /** Why the button can't be used yet, or `null` when it can. */
  blockedBy: string | null;
  onClick: () => void;
}) {
  const enabled = blockedBy === null;
  return (
    <article className="welcome-card" data-ready={enabled} data-disabled={!enabled}>
      <span className="welcome-card-icon">{icon}</span>
      <div className="welcome-card-body">
        <h3>{title}</h3>
        <p title={detail}>{detail}</p>
      </div>
      <div className="welcome-card-side">
        <Button
          iconRight={actionIcon}
          loading={loading}
          disabled={!enabled}
          onClick={onClick}
          {...(blockedBy === null ? {} : { title: blockedBy })}
        >
          {action}
        </Button>
      </div>
    </article>
  );
}
