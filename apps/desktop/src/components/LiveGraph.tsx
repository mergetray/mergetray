import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { currentColorScheme, useColorScheme } from "../lib/colorScheme";
import { layoutLiveGraph } from "../lib/liveGraph";
import { stageSize } from "../lib/liveRings";
import { moveGesture, pressGesture, releaseGesture, type Gesture } from "../lib/liveGesture";
import { readStored, writeStored } from "../lib/storage";
import { CloseIcon, CollapseIcon, ExpandIcon, ChevronIcon } from "./Icons";
import { IconButton } from "./IconButton";
import { LiveScene, RING_LABEL, type ScenePalette } from "./liveGraphScene";

/**
 * Happening now, at the top of Home: you in the middle, your open streams
 * around you by readiness. A band by default; a strip of counts when
 * collapsed; the whole window when expanded.
 */

type LiveGraphMode = "band" | "strip" | "full";
const STORAGE_KEY = "mergetray.happeningNow";

function storedMode(): "band" | "strip" {
  return readStored(STORAGE_KEY) === "strip" ? "strip" : "band";
}

/** Violet isn't one of the app's tones; Waiting is the only thing that uses it. */
const WAITING = { light: "#7a6cb8", dark: "#a297dc" } as const;

function readPalette(element: Element, scheme: "light" | "dark"): ScenePalette {
  const style = getComputedStyle(element);
  const v = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  const faint = v("--text-faint", "#6b6b72");
  return {
    ring: {
      needs_you: v("--accent", "#c03d19"),
      working: v("--active", "#215cc2"),
      waiting: WAITING[scheme],
      idle: faint,
    },
    text: v("--text", "#1d1d1f"),
    muted: v("--text-muted", "#57575e"),
    faint,
    border: v("--border-strong", "#d4d4cf"),
    surface: v("--surface", "#ffffff"),
    pass: v("--done", "#1e7244"),
    fail: v("--danger", "#b83c0a"),
    font: v("--font-sans", "system-ui, sans-serif"),
  };
}

function usePrefersReducedMotion(): boolean {
  const query = "(prefers-reduced-motion: reduce)";
  const [reduced, setReduced] = useState(
    () => typeof window.matchMedia === "function" && window.matchMedia(query).matches,
  );
  useEffect(() => {
    if (typeof window.matchMedia !== "function") return;
    const media = window.matchMedia(query);
    const onChange = () => {
      setReduced(media.matches);
    };
    media.addEventListener("change", onChange);
    return () => {
      media.removeEventListener("change", onChange);
    };
  }, []);
  return reduced;
}

/** Shared hover/focus highlight channel between Overview rows and Happening now. */
export interface LinkedStream {
  get: () => string | null;
  set: (id: string | null) => void;
  clear: (id: string) => void;
  subscribe: (listener: (id: string | null) => void) => () => void;
}

export function createLinkedStream(): LinkedStream {
  let current: string | null = null;
  const listeners = new Set<(id: string | null) => void>();
  const set = (id: string | null) => {
    if (current === id) return;
    current = id;
    for (const listener of listeners) listener(id);
  };
  return {
    get: () => current,
    set,
    clear: (id: string) => {
      if (current === id) set(null);
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

interface LiveGraphProps {
  streams: readonly StreamSummary[];
  onSelectStream: (id: StreamId) => void;
  /** Shared hover link between the Overview list and Happening now. */
  linked: LinkedStream;
}

export function LiveGraph({ streams, onSelectStream, linked }: LiveGraphProps) {
  const [mode, setMode] = useState<LiveGraphMode>(storedMode);
  const graph = useMemo(() => layoutLiveGraph(streams), [streams]);
  const counts = useMemo(() => {
    const tally = { needs_you: 0, working: 0, waiting: 0, idle: 0 };
    for (const node of graph.nodes) tally[node.ring] += 1;
    return tally;
  }, [graph]);

  const change = (next: LiveGraphMode) => {
    setMode(next);
    if (next !== "full") writeStored(STORAGE_KEY, next);
  };

  // The full view is a modal: focus moves in, stays in, and goes back after.
  const sectionRef = useRef<HTMLElement>(null);
  useEffect(() => {
    if (mode !== "full") return;
    const section = sectionRef.current;
    const before = document.activeElement;
    const returnTo = before instanceof HTMLElement && before !== document.body ? before : null;
    section?.querySelector<HTMLElement>(".live-graph-toggle")?.focus();
    return () => {
      const toggle =
        section?.isConnected === true
          ? section.querySelector<HTMLElement>(".live-graph-toggle")
          : null;
      (returnTo?.isConnected === true ? returnTo : toggle)?.focus();
    };
  }, [mode]);

  const onFullKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    if (event.key === "Escape") {
      // Ours alone: nothing underneath the overlay should close too.
      event.preventDefault();
      event.stopPropagation();
      setMode(storedMode());
      return;
    }
    if (event.key !== "Tab") return;
    const focusable = [
      ...event.currentTarget.querySelectorAll<HTMLElement>(
        'button:not([disabled]), [href], input:not([disabled]), [tabindex]:not([tabindex="-1"])',
      ),
    ];
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (first === undefined || last === undefined) return;
    const at = document.activeElement;
    if (event.shiftKey && (at === first || at === event.currentTarget)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && at === last) {
      event.preventDefault();
      first.focus();
    }
  };

  return (
    <section
      ref={sectionRef}
      className={`live-graph live-graph-${mode}`}
      aria-label="Happening now"
      {...(mode === "full"
        ? // Focusable itself, so a click on the canvas keeps focus inside.
          { role: "dialog", "aria-modal": true, tabIndex: -1, onKeyDown: onFullKeyDown }
        : {})}
    >
      <header className="live-graph-head" data-tauri-drag-region={mode === "full" || undefined}>
        <h2 className="live-graph-title">Happening now</h2>
        <ul className="live-graph-counts" aria-label="Streams by readiness">
          {(["needs_you", "working", "waiting"] as const).map((ring) => (
            <li key={ring} className={`live-graph-count live-graph-count-${ring}`}>
              <span className="live-graph-swatch" aria-hidden="true" />
              {RING_LABEL[ring]} <span className="live-graph-number">{counts[ring]}</span>
            </li>
          ))}
        </ul>
        <div className="live-graph-controls">
          {mode !== "full" && (
            <IconButton
              size="compact"
              variant="ghost"
              label={mode === "strip" ? "Show Happening now" : "Collapse Happening now"}
              className={mode === "strip" ? "live-graph-chevron-down" : "live-graph-chevron-up"}
              onClick={() => {
                change(mode === "strip" ? "band" : "strip");
              }}
            >
              <ChevronIcon />
            </IconButton>
          )}
          <IconButton
            size="compact"
            variant="ghost"
            label={mode === "full" ? "Close full view" : "Expand Happening now"}
            className="live-graph-toggle"
            onClick={() => {
              change(mode === "full" ? storedMode() : "full");
            }}
          >
            {mode === "full" ? <CloseIcon /> : <ExpandIcon />}
          </IconButton>
        </div>
      </header>
      {mode !== "strip" && (
        <LiveCanvas
          graph={graph}
          size={stageSize(counts)}
          detailed={mode === "full"}
          linked={linked}
          onSelectStream={(id) => {
            if (mode === "full") setMode(storedMode());
            onSelectStream(id);
          }}
          onExpand={() => {
            change(mode === "full" ? storedMode() : "full");
          }}
        />
      )}
      {mode === "full" && (
        <p className="live-graph-foot">
          <CollapseIcon aria-hidden="true" /> Esc to go back · Double-click to close
        </p>
      )}
      {/* Keyboard and screen readers reach every live stream here. */}
      <ul className="sr-only" aria-label="Streams on the graph">
        {graph.nodes
          .filter((node) => node.ring !== "idle")
          .map((node) => (
            <li key={node.id}>
              <button
                type="button"
                onFocus={() => {
                  linked.set(node.id);
                }}
                onBlur={() => {
                  linked.clear(node.id);
                }}
                onClick={() => {
                  onSelectStream(node.id);
                }}
              >
                {node.title} · {RING_LABEL[node.ring]}
              </button>
            </li>
          ))}
      </ul>
    </section>
  );
}

function LiveCanvas({
  graph,
  size,
  detailed,
  linked,
  onSelectStream,
  onExpand,
}: {
  graph: ReturnType<typeof layoutLiveGraph>;
  /** The band's height, by what it shows; the full view fills the window. */
  size: ReturnType<typeof stageSize>;
  detailed: boolean;
  linked: LinkedStream;
  onSelectStream: (id: StreamId) => void;
  onExpand: () => void;
}) {
  const stageRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const sceneRef = useRef<LiveScene | null>(null);
  const scheme = useColorScheme();
  const reducedMotion = usePrefersReducedMotion();
  const tipRef = useRef<HTMLDivElement>(null);
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  // A press on the canvas: a click on a stream, or a drag that spins the rings.
  const gestureRef = useRef<Gesture>({ kind: "idle" });
  const [spinning, setSpinning] = useState(false);
  // The last press was a drag, so its double-click doesn't expand or close.
  const draggedRef = useRef(false);
  // Looked up from the latest layout, so the tip shows today's title and ring.
  const hovered = hoveredId === null ? null : (graph.nodes.find((n) => n.id === hoveredId) ?? null);
  // The scene and Home follow the hovered stream only while it's on the
  // graph, so one that leaves lets go of the mark and the linked row too.
  const activeId = hovered?.id ?? null;

  useLayoutEffect(() => {
    const canvas = canvasRef.current;
    const stage = stageRef.current;
    // jsdom has no 2D canvas; the graph is decoration over the list there.
    if (canvas === null || stage === null || navigator.userAgent.includes("jsdom")) return;
    const context = canvas.getContext("2d");
    if (context === null) return;
    // Options, palette and graph follow in the effects below, in that order.
    const scene = new LiveScene(canvas, context, readPalette(stage, currentColorScheme()), {
      detailed: false,
      reducedMotion: false,
    });
    sceneRef.current = scene;
    const observer = new ResizeObserver(() => {
      scene.resize(stage.clientWidth, stage.clientHeight);
    });
    observer.observe(stage);
    scene.resize(stage.clientWidth, stage.clientHeight);
    // Scrolled out of view, the drift stops drawing; it costs nothing there.
    const sight =
      typeof IntersectionObserver === "function"
        ? new IntersectionObserver((entries) => {
            const entry = entries[entries.length - 1];
            if (entry !== undefined) scene.setVisible(entry.isIntersecting);
          })
        : null;
    sight?.observe(stage);
    return () => {
      observer.disconnect();
      sight?.disconnect();
      scene.dispose();
      sceneRef.current = null;
    };
  }, []);

  useEffect(() => {
    sceneRef.current?.setOptions({ detailed, reducedMotion });
  }, [detailed, reducedMotion]);
  useEffect(() => {
    const stage = stageRef.current;
    if (stage !== null) sceneRef.current?.setPalette(readPalette(stage, scheme));
  }, [scheme]);
  useEffect(() => {
    sceneRef.current?.setGraph(graph);
  }, [graph]);
  useEffect(() => {
    sceneRef.current?.setHighlight(linked.get());
    return linked.subscribe((id) => {
      sceneRef.current?.setHighlight(id);
    });
  }, [linked]);
  // The tip rides on the hovered stream each frame it's drawn, as it glides
  // between rings or the band resizes, without a React render per frame.
  useLayoutEffect(() => {
    const scene = sceneRef.current;
    if (scene === null || activeId === null) return;
    const place = (at: { x: number; y: number; r: number } | null) => {
      const tip = tipRef.current;
      if (tip === null) return;
      tip.style.visibility = at === null ? "hidden" : "visible";
      if (at === null) return;
      tip.style.left = `${String(at.x)}px`;
      tip.style.top = `${String(at.y - at.r - 10)}px`;
    };
    place(scene.positionOf(activeId));
    scene.track(place);
    return () => {
      scene.track(null);
    };
  }, [activeId]);
  // Before paint, so the scene drops the hovered label in the frame its tip appears.
  useLayoutEffect(() => {
    sceneRef.current?.setHover(activeId);
  }, [activeId]);
  const lastHoveredRef = useRef<string | null>(null);
  useEffect(() => {
    const previous = lastHoveredRef.current;
    lastHoveredRef.current = activeId;
    if (activeId !== null) linked.set(activeId);
    else if (previous !== null) linked.clear(previous);
  }, [activeId, linked]);
  useEffect(
    () => () => {
      const previous = lastHoveredRef.current;
      lastHoveredRef.current = null;
      if (previous !== null) linked.clear(previous);
    },
    [linked],
  );

  const hover = (id: string | null) => {
    if (id !== hoveredId) setHoveredId(id);
  };

  const endGesture = (event: ReactPointerEvent<HTMLCanvasElement>) => {
    const { select, dragged } = releaseGesture(gestureRef.current);
    gestureRef.current = { kind: "idle" };
    draggedRef.current = dragged;
    if (event.currentTarget.hasPointerCapture(event.pointerId))
      event.currentTarget.releasePointerCapture(event.pointerId);
    sceneRef.current?.setDragging(false);
    setSpinning(false);
    return select;
  };

  const pointAt = (event: ReactMouseEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    return { x: event.clientX - rect.left, y: event.clientY - rect.top };
  };

  return (
    <div className={`live-graph-stage live-graph-stage-${size}`} ref={stageRef}>
      <canvas
        ref={canvasRef}
        className="live-graph-canvas"
        aria-hidden="true"
        style={{ cursor: spinning ? "grabbing" : hovered === null ? "grab" : "pointer" }}
        // The rings hold still under the pointer, so a stream is easy to hit
        // and its tooltip stays put.
        onPointerEnter={() => {
          sceneRef.current?.setPaused(true);
        }}
        onPointerDown={(event) => {
          const scene = sceneRef.current;
          if (event.button !== 0 || scene === null) return;
          const at = pointAt(event);
          gestureRef.current = pressGesture(
            scene.hit(at.x, at.y)?.id ?? null,
            at,
            scene.angleAt(at.x, at.y),
          );
          event.currentTarget.setPointerCapture(event.pointerId);
        }}
        onPointerMove={(event) => {
          const scene = sceneRef.current;
          // Also here, for a pointer already over the canvas when it appears.
          scene?.setPaused(true);
          const at = pointAt(event);
          if (scene !== null) {
            const moved = moveGesture(gestureRef.current, at, scene.angleAt(at.x, at.y));
            gestureRef.current = moved.gesture;
            if (moved.gesture.kind === "spin") {
              // The tooltip would only chase a moving stream; it waits.
              if (!spinning) {
                setSpinning(true);
                scene.setDragging(true);
                hover(null);
              }
              if (moved.rotate !== 0) scene.spinBy(moved.rotate);
              return;
            }
          }
          hover(scene?.hit(at.x, at.y)?.id ?? null);
        }}
        onPointerUp={(event) => {
          const select = endGesture(event);
          if (select !== null) onSelectStream(select);
          const at = pointAt(event);
          hover(sceneRef.current?.hit(at.x, at.y)?.id ?? null);
        }}
        onPointerCancel={(event) => {
          endGesture(event);
        }}
        onPointerLeave={() => {
          sceneRef.current?.setPaused(false);
          hover(null);
        }}
        onDoubleClick={(event) => {
          if (draggedRef.current) return;
          const { x, y } = pointAt(event);
          if ((sceneRef.current?.hit(x, y) ?? null) === null) onExpand();
        }}
      />
      {hovered !== null && (
        <div className="live-graph-tip" ref={tipRef} role="presentation">
          <div className="live-graph-tip-title">{hovered.title}</div>
          <div className="live-graph-tip-meta">
            <span className={`live-graph-tip-ring live-graph-count-${hovered.ring}`}>
              <span className="live-graph-swatch" aria-hidden="true" />
              {RING_LABEL[hovered.ring]}
            </span>
            {hovered.nextAction !== "" && <span>{hovered.nextAction}</span>}
          </div>
        </div>
      )}
    </div>
  );
}
