import { useMutation } from "@tanstack/react-query";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import mergeTrayIcon from "../../src-tauri/icons/icon.png";
import { apiErrorOf, backend } from "../api";
import { useDispatch, useRunningSetupTerminals, useSettings } from "../api/queries";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { SetupStatus } from "../bindings/SetupStatus";
import type { SetupTarget } from "../bindings/SetupTarget";
import type { TerminalId } from "../bindings/TerminalId";
import type { ToolSetupStatus } from "../bindings/ToolSetupStatus";
import { AGENTS, type Agent } from "../lib/sessionProviders";
import { AGENT_SPOOFS } from "../lib/agentSpoof";
import { repositoryLabel } from "../lib/repository";
import { welcomeSteps, type StepState } from "../lib/welcomeSteps";
import { useOnboardingSetup } from "../lib/useSetupTools";
import { Button } from "./Button";
import {
  ArrowRightIcon,
  BranchIcon,
  CheckIcon,
  FolderIcon,
  MergeTrayIcon,
  PlusIcon,
  PullRequestIcon,
} from "./Icons";
import { ErrorNotice } from "./ErrorNotice";
import { SegmentedControl } from "./SegmentedControl";
import { TerminalView, terminalSize } from "./TerminalView";

const GIT_SETUP_URL = "https://git-scm.com/downloads/mac";
const GITHUB_CLI_SETUP_URL = "https://cli.github.com";

interface WelcomeProps {
  repositories: RepositoryView[];
  onRegisterRepository: (initialPath?: string) => void;
  onNewStream: () => void;
  creatingStream?: boolean;
}

function isAgentReady(tool: ToolSetupStatus): boolean {
  return tool.path !== null && tool.auth !== "signed_out";
}

/** First run, until the first stream: connect an agent, add a repository, create a stream. */
export function Welcome({
  repositories,
  onRegisterRepository,
  onNewStream,
  creatingStream = false,
}: WelcomeProps) {
  const { status, error, refetch, canSpoof, spoof, setSpoof } = useOnboardingSetup();
  const anyAgentInstalled =
    status !== undefined && AGENTS.some((agent) => status[agent.command].path !== null);
  const anyAgentReady =
    status !== undefined && AGENTS.some((agent) => isAgentReady(status[agent.command]));
  const [agentStep, repositoryStep, streamStep] = welcomeSteps({
    agent: anyAgentReady,
    repositories: repositories.length,
  });
  const gitMissing = status?.git === null;
  const agentBlockedBy =
    agentStep === "done"
      ? null
      : anyAgentInstalled
        ? "Sign in to a coding agent first."
        : "Connect a coding agent first.";
  const repoBlockedBy = agentBlockedBy ?? (gitMissing ? "Install Git first." : null);
  const streamBlockedBy =
    agentBlockedBy ?? (repositoryStep !== "done" ? "Add a repository first." : null);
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
          {status ? (
            <AgentCards status={status} onCheck={refetch} />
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
          {status !== undefined && (
            <>
              <GitSetupCard git={status.git} onCheck={refetch} />
              <GithubCliSetupCard
                gh={status.gh}
                canInstall={status.canInstallGh}
                onCheck={refetch}
              />
            </>
          )}
          {repositories.length === 0 ? (
            <StepCard
              icon={<FolderIcon />}
              title="Git repository"
              detail="Choose an existing Git repository on this Mac."
              action="Choose a folder"
              loading={chooseFolder.isPending}
              blockedBy={repoBlockedBy}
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
              blockedBy={repoBlockedBy}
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

/** `onCheck` looks for tools and sign-in status again while setup runs. */
function AgentCards({ status, onCheck }: { status: SetupStatus; onCheck: () => void }) {
  const settings = useSettings();
  const save = useDispatch(undefined, { errorNotice: "global" });
  const selected = settings.data?.defaultAgent ?? null;
  return (
    <div className="welcome-cards" role="radiogroup" aria-label="Agent for new sessions">
      {AGENTS.map((agent) => (
        <AgentCard
          key={agent.id}
          agent={agent}
          tool={status[agent.command]}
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

/** A setup terminal shown in a card: running, or ended. */
interface SetupSession {
  terminalId: TerminalId;
  target: SetupTarget;
  ended: boolean;
}

/** How often to re-check tools and auth while a setup terminal runs. */
const INSTALL_CHECK_MS = 3000;
/** The setup terminal's height, from `.welcome-setup .terminal-view` in styles.css. */
const SETUP_TERMINAL_HEIGHT = 240;

function useSetupTerminal(
  cardRef: RefObject<HTMLElement | null>,
  onCheck: () => void,
  keepPolling: (target: SetupTarget) => boolean,
) {
  const dispatch = useDispatch();
  const closeOnLeave = useDispatch(undefined, { errorNotice: "global" });
  const closeMutation = useRef(closeOnLeave.mutate);
  const [setup, setSetup] = useState<SetupSession | null>(null);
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
  const shouldPoll = settingUp && keepPolling(setup.target);
  useEffect(() => {
    if (!shouldPoll) return;
    const timer = setInterval(() => {
      check.current();
    }, INSTALL_CHECK_MS);
    return () => {
      clearInterval(timer);
    };
  }, [shouldPoll]);

  const open = (target: SetupTarget) => {
    if (setup !== null && !setup.ended) {
      closeOnLeave.mutate({ type: "close_setup_terminal", terminalId: setup.terminalId });
    }
    // Start the shell at the panel's size: zsh pads its first prompt to it.
    const element = cardRef.current;
    const style = element && getComputedStyle(element);
    const width =
      element && style
        ? element.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
        : 600;
    dispatch.mutate(
      {
        type: "open_setup_terminal",
        target,
        ...terminalSize(width, SETUP_TERMINAL_HEIGHT),
      },
      {
        onSuccess: (outcome) => {
          if (outcome.type === "setup_terminal_opened") {
            seenRunning.current = null;
            setSetup({ terminalId: outcome.terminalId, target: outcome.target, ended: false });
          }
        },
      },
    );
  };

  const close = () => {
    if (setup !== null && !setup.ended)
      dispatch.mutate({ type: "close_setup_terminal", terminalId: setup.terminalId });
    setSetup(null);
  };

  const onExit = () => {
    setSetup((current) => current && { ...current, ended: true });
    check.current();
  };

  return { setup, open, close, onExit, dispatch };
}

function AgentCard({
  agent,
  tool,
  selected,
  onSelect,
  onCheck,
}: {
  agent: Agent;
  tool: ToolSetupStatus;
  selected: boolean;
  onSelect: () => void;
  onCheck: () => void;
}) {
  const card = useRef<HTMLElement>(null);
  const installed = tool.path !== null;
  const auth = tool.auth;
  const signedIn = installed && auth === "signed_in";
  const needsSignIn = installed && auth === "signed_out";
  const ready = isAgentReady(tool);

  const { setup, open, close, onExit, dispatch } = useSetupTerminal(card, onCheck, (target) =>
    target.kind === "install_agent" ? !installed : !signedIn,
  );

  const openInstall = () => {
    open({ kind: "install_agent", agent: agent.id });
  };
  const openSignIn = () => {
    open({ kind: "sign_in_agent", agent: agent.id });
  };

  return (
    <article
      ref={card}
      className="welcome-card"
      data-ready={ready}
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
        {signedIn ? (
          <span className="agent-card-status">Signed in</span>
        ) : needsSignIn ? (
          <span className="agent-card-status" data-tone="warning">
            Not signed in
          </span>
        ) : installed ? (
          <span className="agent-card-status">Installed</span>
        ) : selected ? (
          <span className="text-[var(--text-muted)]">Not installed</span>
        ) : null}
        {installed && auth === "unknown" && setup === null && (
          <Button variant="link" onClick={openSignIn}>
            Sign in
          </Button>
        )}
        {(ready || (!installed && selected)) && (
          <button
            type="button"
            role="radio"
            aria-checked={selected}
            className="agent-card-choice"
            disabled={!ready}
            onClick={onSelect}
          >
            <span className="agent-radio" aria-hidden="true" />
            {selected ? "Default agent" : "Make default"}
          </button>
        )}
        {setup !== null ? (
          <Button onClick={close}>Close</Button>
        ) : !installed ? (
          <Button
            loading={dispatch.isPending}
            iconRight={<ArrowRightIcon />}
            disabled={dispatch.isPending}
            onClick={openInstall}
          >
            Install via terminal
          </Button>
        ) : needsSignIn ? (
          <Button
            loading={dispatch.isPending}
            iconRight={<ArrowRightIcon />}
            disabled={dispatch.isPending}
            onClick={openSignIn}
          >
            Sign in via terminal
          </Button>
        ) : null}
      </div>
      {dispatch.isError && (
        <div className="welcome-setup">
          <ErrorNotice error={apiErrorOf(dispatch.error)} />
        </div>
      )}
      {setup !== null && (
        <div className="welcome-setup">
          <p className="welcome-setup-hint">
            {setup.target.kind === "install_agent" ? (
              signedIn ? (
                <>
                  {agent.name} is installed and signed in.{" "}
                  <Button variant="link" onClick={close}>
                    Close terminal
                  </Button>
                </>
              ) : installed ? (
                <>
                  {agent.name} is installed.{" "}
                  <Button variant="link" onClick={openSignIn}>
                    Sign in via terminal
                  </Button>{" "}
                  in a fresh shell, or{" "}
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
              )
            ) : signedIn ? (
              <>
                {agent.name} is signed in.{" "}
                <Button variant="link" onClick={close}>
                  Close terminal
                </Button>
              </>
            ) : setup.ended ? (
              <>
                The shell ended before {agent.name} was signed in.{" "}
                <Button variant="link" onClick={openSignIn}>
                  Try again
                </Button>{" "}
                <Button variant="link" onClick={close}>
                  Close terminal
                </Button>
              </>
            ) : agent.id === "pi" ? (
              <>
                Press Return to open Pi, then run <code>/login</code> to connect a provider.{" "}
                <Button variant="link" onClick={() => void backend.openUrl(agent.setupUrl)}>
                  Setup guide
                </Button>
              </>
            ) : (
              <>
                Press Return to run <code>{agent.signInCommand}</code> and sign in.{" "}
                <Button variant="link" onClick={() => void backend.openUrl(agent.setupUrl)}>
                  Setup guide
                </Button>
              </>
            )}
          </p>
          <TerminalView
            key={setup.terminalId}
            terminalId={setup.terminalId}
            interactive={!setup.ended}
            onExit={onExit}
          />
        </div>
      )}
    </article>
  );
}

function GitSetupCard({ git, onCheck }: { git: string | null; onCheck: () => void }) {
  const card = useRef<HTMLElement>(null);
  const installed = git !== null;
  const { setup, open, close, onExit, dispatch } = useSetupTerminal(
    card,
    onCheck,
    () => !installed,
  );
  if (installed && setup === null) return null;

  return (
    <article ref={card} className="welcome-card" data-ready={installed} aria-label="Git">
      <span className="welcome-card-icon">
        <BranchIcon />
      </span>
      <div className="welcome-card-body">
        <h3>Git</h3>
        <p>Required to add repositories and create worktrees.</p>
      </div>
      <div className="welcome-card-side">
        {installed ? (
          <span className="agent-card-status">Installed</span>
        ) : (
          <span className="agent-card-status" data-tone="warning">
            Not installed
          </span>
        )}
        {setup !== null ? (
          <Button onClick={close}>Close</Button>
        ) : (
          <Button
            loading={dispatch.isPending}
            iconRight={<ArrowRightIcon />}
            disabled={dispatch.isPending}
            onClick={() => {
              open({ kind: "install_git" });
            }}
          >
            Install via terminal
          </Button>
        )}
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
                Git is installed.{" "}
                <Button variant="link" onClick={close}>
                  Close terminal
                </Button>
              </>
            ) : setup.ended ? (
              <>
                The shell ended before Git was installed.{" "}
                <Button variant="link" onClick={onCheck}>
                  Check again
                </Button>
              </>
            ) : (
              <>
                Press Return to install Apple’s Command Line Tools.{" "}
                <Button variant="link" onClick={() => void backend.openUrl(GIT_SETUP_URL)}>
                  Install guide
                </Button>
              </>
            )}
          </p>
          <TerminalView
            key={setup.terminalId}
            terminalId={setup.terminalId}
            interactive={!setup.ended}
            onExit={onExit}
          />
        </div>
      )}
    </article>
  );
}

function GithubCliSetupCard({
  gh,
  canInstall,
  onCheck,
}: {
  gh: ToolSetupStatus;
  canInstall: boolean;
  onCheck: () => void;
}) {
  const card = useRef<HTMLElement>(null);
  const installed = gh.path !== null;
  const signedIn = installed && gh.auth === "signed_in";
  const needsAttention = !installed || gh.auth === "signed_out";
  const { setup, open, close, onExit, dispatch } = useSetupTerminal(card, onCheck, (target) =>
    target.kind === "install_github_cli" ? !installed : !signedIn,
  );
  if (!needsAttention && setup === null) return null;

  const openInstall = () => {
    open({ kind: "install_github_cli" });
  };
  const openSignIn = () => {
    open({ kind: "sign_in_github_cli" });
  };

  return (
    <article ref={card} className="welcome-card" data-ready={signedIn} aria-label="GitHub CLI">
      <span className="welcome-card-icon">
        <PullRequestIcon />
      </span>
      <div className="welcome-card-body">
        <h3>GitHub CLI</h3>
        <p>
          Optional. Needed for GitHub issues, pull requests, GitHub triggers, and GitHub clones
          without origin/HEAD.
        </p>
      </div>
      <div className="welcome-card-side">
        {signedIn ? (
          <span className="agent-card-status">Signed in</span>
        ) : installed ? (
          <span className="agent-card-status" data-tone="warning">
            Not signed in
          </span>
        ) : (
          <span className="agent-card-status" data-tone="warning">
            Not installed
          </span>
        )}
        {setup !== null ? (
          <Button onClick={close}>Close</Button>
        ) : installed ? (
          <Button
            loading={dispatch.isPending}
            iconRight={<ArrowRightIcon />}
            disabled={dispatch.isPending}
            onClick={openSignIn}
          >
            Sign in via terminal
          </Button>
        ) : canInstall ? (
          <Button
            loading={dispatch.isPending}
            iconRight={<ArrowRightIcon />}
            disabled={dispatch.isPending}
            onClick={openInstall}
          >
            Install via terminal
          </Button>
        ) : (
          <>
            <Button variant="link" onClick={onCheck}>
              Check again
            </Button>
            <Button
              iconRight={<ArrowRightIcon />}
              onClick={() => void backend.openUrl(GITHUB_CLI_SETUP_URL)}
            >
              Install guide
            </Button>
          </>
        )}
      </div>
      {dispatch.isError && (
        <div className="welcome-setup">
          <ErrorNotice error={apiErrorOf(dispatch.error)} />
        </div>
      )}
      {setup !== null && (
        <div className="welcome-setup">
          <p className="welcome-setup-hint">
            {setup.target.kind === "install_github_cli" ? (
              signedIn ? (
                <>
                  GitHub CLI is installed and signed in.{" "}
                  <Button variant="link" onClick={close}>
                    Close terminal
                  </Button>
                </>
              ) : installed ? (
                <>
                  GitHub CLI is installed.{" "}
                  <Button variant="link" onClick={openSignIn}>
                    Sign in via terminal
                  </Button>{" "}
                  in a fresh shell, or{" "}
                  <Button variant="link" onClick={close}>
                    Close terminal
                  </Button>
                </>
              ) : setup.ended ? (
                <>
                  The shell ended before GitHub CLI was installed.{" "}
                  <Button variant="link" onClick={() => void backend.openUrl(GITHUB_CLI_SETUP_URL)}>
                    Install guide
                  </Button>
                </>
              ) : (
                <>
                  Press Return to install with Homebrew.{" "}
                  <Button variant="link" onClick={() => void backend.openUrl(GITHUB_CLI_SETUP_URL)}>
                    Install guide
                  </Button>
                </>
              )
            ) : signedIn ? (
              <>
                GitHub CLI is signed in.{" "}
                <Button variant="link" onClick={close}>
                  Close terminal
                </Button>
              </>
            ) : setup.ended ? (
              <>
                The shell ended before GitHub CLI was signed in.{" "}
                <Button variant="link" onClick={openSignIn}>
                  Try again
                </Button>{" "}
                <Button variant="link" onClick={close}>
                  Close terminal
                </Button>
              </>
            ) : (
              <>
                Press Return to run <code>gh auth login</code> and sign in to GitHub.
              </>
            )}
          </p>
          <TerminalView
            key={setup.terminalId}
            terminalId={setup.terminalId}
            interactive={!setup.ended}
            onExit={onExit}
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
