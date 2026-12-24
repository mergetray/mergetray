import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { apiErrorOf, backend } from "../api";
import { useSimulatorDevice, useSimulatorInput } from "../api/queries";
import type { PlacedButton } from "../lib/simulatorFrame";
import {
  devicePoint,
  frameLayout,
  gestureInput,
  keyInput,
  type Point,
} from "../lib/simulatorFrame";
import type { ServerId } from "../bindings/ServerId";
import type { SimulatorDevice } from "../bindings/SimulatorDevice";
import type { SimulatorFeed } from "../bindings/SimulatorFeed";
import type { SimulatorInput } from "../bindings/SimulatorInput";
import type { StreamId } from "../bindings/StreamId";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { HomeIcon } from "./Icons";
import { Spinner } from "./Spinner";

interface SimulatorPreviewProps {
  streamId: StreamId;
  serverId: ServerId;
  udid: string;
  toolbar: HTMLElement | null | undefined;
  /** Picks which server shows, when there are several. */
  switcher: ReactNode;
  /** Shutdown and the server's output. */
  controls: ReactNode;
  /** Shown above the device. */
  notice: ReactNode;
}

/** A server's iOS Simulator in its device frame, live, taking taps and typing. */
export function SimulatorPreview({
  streamId,
  serverId,
  udid,
  toolbar,
  switcher,
  controls,
  notice,
}: SimulatorPreviewProps) {
  const device = useSimulatorDevice(streamId, serverId, udid);
  const input = useSimulatorInput(streamId, serverId);
  const frame = useSimulatorFrame(streamId, serverId, udid);
  const send = (next: SimulatorInput) => {
    input.mutate(next);
  };
  const ready = device.data?.inputAvailable === true;
  const bar = (
    <div className="design-toolbar">
      {switcher && <div className="flex-none">{switcher}</div>}
      <span className="simulator-name">{device.data?.name ?? "Simulator"}</span>
      <IconButton
        variant="ghost"
        size="standard"
        label="Home"
        disabled={!ready}
        onClick={() => {
          send({ kind: "button", button: "home" });
        }}
      >
        <HomeIcon />
      </IconButton>
      <div className="ml-auto flex flex-none items-center gap-2 pl-2">{controls}</div>
    </div>
  );
  return (
    <div className="design-tab">
      {toolbar === undefined ? bar : toolbar && createPortal(bar, toolbar)}
      {notice}
      {device.data && !device.data.inputAvailable && (
        <p className="simulator-banner">
          Tapping and typing need AXe. Install it with{" "}
          <code className="mono">{device.data.inputInstall}</code>, then come back to this window.
        </p>
      )}
      {device.isError && <ErrorNotice error={apiErrorOf(device.error)} />}
      {input.isError && <ErrorNotice error={apiErrorOf(input.error)} />}
      {frame.error !== null && <ErrorNotice error={apiErrorOf(frame.error)} />}
      {frame.stopped !== null && (
        <p className="simulator-banner" role="status">
          {frame.stopped} Trying again…
        </p>
      )}
      <div className="design-stage simulator-stage">
        {device.data ? (
          <DeviceFrame device={device.data} frame={frame.src} onInput={ready ? send : null} />
        ) : (
          device.isPending && <Spinner label="Finding the simulator" />
        )}
      </div>
    </div>
  );
}

/** How long after the screen stops coming Design asks for it again. */
const REATTACH_MS = 3000;

/** The latest screen of a simulator, while this window shows it. */
function useSimulatorFrame(streamId: StreamId, serverId: ServerId, udid: string) {
  const [src, setSrc] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  /** Why the screen stopped coming, until it comes again. */
  const [stopped, setStopped] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    let token: number | null = null;
    let wanted = false;
    let retry = 0;
    let attaching: Promise<void> = Promise.resolve();
    const onFeed = (feed: SimulatorFeed) => {
      if (feed.kind === "frame") {
        setSrc(`data:image/jpeg;base64,${feed.frame.jpeg}`);
        setStopped(null);
        return;
      }
      // The core already let this viewer go: try again in a moment, as the
      // simulator may be rebooting.
      token = null;
      wanted = false;
      setStopped(feed.reason);
      window.clearTimeout(retry);
      if (!alive) return;
      retry = window.setTimeout(() => {
        if (alive && !document.hidden) attach();
      }, REATTACH_MS);
    };
    const attach = () => {
      if (wanted) return;
      wanted = true;
      attaching = attaching.then(() =>
        backend
          .attachSimulator(streamId, serverId, onFeed)
          .then(
            async (got) => {
              token = got;
              setError(null);
              // Hidden again while attaching: stop right away.
              if (!wanted) await detach();
            },
            (failed: unknown) => {
              wanted = false;
              // No retry follows a failed attach, so the error replaces any
              // "Trying again" banner.
              setStopped(null);
              setError(failed);
            },
          ),
      );
    };
    const detach = async () => {
      if (token === null) return;
      const stopping = token;
      token = null;
      await backend.detachSimulator(stopping).catch((failed: unknown) => {
        console.warn("Simulator:", failed);
      });
    };
    // Frames cost a screenshot each, so they stop while the window is hidden.
    const visibility = () => {
      if (document.hidden) {
        window.clearTimeout(retry);
        wanted = false;
        attaching = attaching.then(detach);
      } else {
        attach();
      }
    };
    visibility();
    document.addEventListener("visibilitychange", visibility);
    return () => {
      alive = false;
      window.clearTimeout(retry);
      document.removeEventListener("visibilitychange", visibility);
      wanted = false;
      attaching = attaching.then(detach);
    };
  }, [streamId, serverId, udid]);
  return { src, error, stopped };
}

/** A touch on the screen: where it started, in device points, and when. */
interface Touch {
  pointer: number;
  from: Point;
  at: number;
}

/** Typed characters wait this long for more, so a word goes as one `type`. */
const TYPE_BATCH_MS = 120;

function DeviceFrame({
  device,
  frame,
  onInput,
}: {
  device: SimulatorDevice;
  frame: string | null;
  /** Null while input isn't possible: the screen only shows. */
  onInput: ((input: SimulatorInput) => void) | null;
}) {
  const layout = frameLayout(device);
  const stage = useRef<HTMLDivElement>(null);
  const screen = useRef<HTMLDivElement>(null);
  const [scale, setScale] = useState(1);
  const touch = useRef<Touch | null>(null);
  const typed = useRef({ text: "", timer: 0 });
  const [ripples, setRipples] = useState<{ id: number; point: Point }[]>([]);
  // Fits the whole device in the stage, never above its size in points.
  useEffect(() => {
    const box = stage.current?.parentElement;
    if (!box) return;
    const fit = () => {
      const room = Math.min(
        (box.clientWidth - 32) / layout.width,
        (box.clientHeight - 32) / layout.height,
      );
      setScale(Math.max(0.2, Math.min(1, room)));
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(box);
    return () => {
      observer.disconnect();
    };
  }, [layout.width, layout.height]);
  useEffect(
    () => () => {
      window.clearTimeout(typed.current.timer);
    },
    [],
  );
  const flushTyping = () => {
    window.clearTimeout(typed.current.timer);
    const { text } = typed.current;
    typed.current.text = "";
    if (text && onInput) onInput({ kind: "type", text });
  };
  const pointOf = (event: { clientX: number; clientY: number }) => {
    const drawn = screen.current?.getBoundingClientRect();
    if (!drawn) return null;
    return devicePoint({ x: event.clientX, y: event.clientY }, drawn, device.screen);
  };
  const ripple = (point: Point) => {
    const id = performance.now();
    setRipples((current) => [...current, { id, point }]);
    window.setTimeout(() => {
      setRipples((current) => current.filter((entry) => entry.id !== id));
    }, 450);
  };
  const { chrome } = device;
  const under = layout.buttons.filter((placed) => !placed.button.onTop);
  const over = layout.buttons.filter((placed) => placed.button.onTop);
  const pressButton =
    onInput &&
    ((placed: PlacedButton) => {
      if (placed.button.press) onInput({ kind: "button", button: placed.button.press });
    });
  return (
    <div
      ref={stage}
      className="simulator-device"
      style={{ width: layout.width * scale, height: layout.height * scale }}
    >
      <div
        className="simulator-device-inner"
        style={{ width: layout.width, height: layout.height, transform: `scale(${String(scale)})` }}
      >
        {under.map((placed) => (
          <BezelButton key={placed.button.name} placed={placed} onPress={pressButton} />
        ))}
        {chrome ? (
          <img
            className="simulator-bezel"
            src={chrome.composite}
            alt=""
            draggable={false}
            style={{
              left: layout.bezel.x,
              top: layout.bezel.y,
              width: layout.bezel.width,
              height: layout.bezel.height,
            }}
          />
        ) : (
          <div
            className="simulator-bezel simulator-bezel-plain"
            style={{
              left: layout.bezel.x,
              top: layout.bezel.y,
              width: layout.bezel.width,
              height: layout.bezel.height,
              borderRadius: layout.radius + layout.screen.x,
            }}
          />
        )}
        <div
          ref={screen}
          className="simulator-screen"
          role="application"
          aria-label={
            onInput
              ? `${device.name} screen. Click to tap, drag to swipe, hold to long-press, and type to type.`
              : `${device.name} screen`
          }
          tabIndex={0}
          data-input={onInput ? "on" : "off"}
          style={{
            left: layout.screen.x,
            top: layout.screen.y,
            width: layout.screen.width,
            height: layout.screen.height,
            ...(chrome?.mask
              ? {
                  maskImage: `url("${chrome.mask}")`,
                  maskSize: "100% 100%",
                  WebkitMaskImage: `url("${chrome.mask}")`,
                  WebkitMaskSize: "100% 100%",
                }
              : { borderRadius: layout.radius }),
          }}
          onPointerDown={(event) => {
            if (!onInput || event.button !== 0) return;
            const from = pointOf(event);
            if (!from) return;
            event.currentTarget.focus();
            event.currentTarget.setPointerCapture(event.pointerId);
            flushTyping();
            touch.current = { pointer: event.pointerId, from, at: performance.now() };
          }}
          onPointerUp={(event) => {
            const started = touch.current;
            touch.current = null;
            if (!onInput || started?.pointer !== event.pointerId) return;
            const to = pointOf(event) ?? started.from;
            const gesture = gestureInput(started.from, to, performance.now() - started.at);
            if (gesture.kind !== "swipe") ripple(started.from);
            onInput(gesture);
          }}
          onPointerCancel={() => {
            touch.current = null;
          }}
          onKeyDown={(event) => {
            if (!onInput) return;
            const key = keyInput(event);
            if (!key) return;
            event.preventDefault();
            if (key.kind === "type") {
              typed.current.text += key.text;
              window.clearTimeout(typed.current.timer);
              typed.current.timer = window.setTimeout(flushTyping, TYPE_BATCH_MS);
            } else {
              flushTyping();
              onInput(key);
            }
          }}
          onBlur={flushTyping}
        >
          {frame ? (
            <img src={frame} alt="" draggable={false} />
          ) : (
            <span className="simulator-waiting">
              <Spinner label="Waiting for the screen" />
            </span>
          )}
          {ripples.map(({ id, point }) => (
            <span
              key={id}
              className="simulator-ripple"
              style={{
                left: `${String((point.x / device.screen.width) * 100)}%`,
                top: `${String((point.y / device.screen.height) * 100)}%`,
              }}
            />
          ))}
        </div>
        {over.map((placed) => (
          <BezelButton key={placed.button.name} placed={placed} onPress={pressButton} />
        ))}
      </div>
    </div>
  );
}

/** One of the bezel's hardware buttons. It slides out under the pointer and presses when AXe can press it. */
function BezelButton({
  placed,
  onPress,
}: {
  placed: PlacedButton;
  onPress: ((placed: PlacedButton) => void) | null;
}) {
  const [hover, setHover] = useState(false);
  const [down, setDown] = useState(false);
  const { button } = placed;
  const where = hover ? placed.rollover : placed.normal;
  const pressable = onPress !== null && button.press !== null;
  return (
    <button
      type="button"
      className="simulator-hardware"
      aria-label={button.title || button.name}
      title={
        button.press === null
          ? `${button.title || button.name}: the simulator can't press this from MergeTray`
          : button.title || button.name
      }
      disabled={!pressable}
      style={{ left: where.x, top: where.y, width: button.width, height: button.height }}
      onPointerEnter={() => {
        setHover(true);
      }}
      onPointerLeave={() => {
        setHover(false);
        setDown(false);
      }}
      onPointerDown={() => {
        setDown(true);
      }}
      onPointerUp={() => {
        setDown(false);
      }}
      onClick={() => {
        onPress?.(placed);
      }}
    >
      <img
        src={down && button.imageDown ? button.imageDown : button.image}
        alt=""
        draggable={false}
      />
    </button>
  );
}
