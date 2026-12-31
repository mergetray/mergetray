import { useEffect, useRef, useState } from "react";

import { apiErrorOf, backend } from "../api";
import { useAssistantName, useDispatch, useVoiceStatus } from "../api/queries";
import type { OracleVoiceConfig } from "../bindings/OracleVoiceConfig";
import type { OracleVoicePause } from "../bindings/OracleVoicePause";
import { clearSettingsFocus, useSettingsFocus } from "../lib/settingsFocus";
import { playSample } from "../lib/voice/player";
import { VOICE_PAUSE_TIMINGS } from "../lib/voice/turnDetection";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Field } from "./Field";
import { MicrophoneIcon } from "./Icons";
import { Select } from "./Select";
import { Slider } from "./Slider";
import { TextInput } from "./TextInput";

const KEYS_PAGE = "https://platform.openai.com/api-keys";

const PAUSE_CHOICES: readonly OracleVoicePause[] = ["quick", "balanced", "patient"];

const PAUSE_LABELS: Record<OracleVoicePause, string> = {
  quick: "Quick",
  balanced: "Balanced",
  patient: "Patient",
};

function pauseSummary(pause: OracleVoicePause): string {
  const { finishedPauseMs, endSilenceMs } = VOICE_PAUSE_TIMINGS[pause];
  return `Sends after ${String(finishedPauseMs / 1000)} s on a finished sentence, or ${String(endSilenceMs / 1000)} s mid-thought.`;
}

function voiceLabel(name: string) {
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/** Samples rendered this run, by voice and speed. */
const samples = new Map<string, string[]>();

/** Plays `voice`'s sample, from the cache after the first time. */
async function playVoiceSample(
  voice: string,
  { speedPercent, volumePercent }: OracleVoiceConfig,
): Promise<void> {
  const key = `${voice}:${String(speedPercent)}`;
  const cached = samples.get(key);
  await playSample(async (play) => {
    if (cached !== undefined) {
      for (const chunk of cached) play(chunk);
      return;
    }
    const chunks: string[] = [];
    await backend.voiceSample(voice, (event) => {
      if (event.type !== "audio") return;
      chunks.push(event.pcm);
      play(event.pcm);
    });
    if (chunks.length > 0) samples.set(key, chunks);
  }, volumePercent);
}

/** Voice sections on screen, so a pending focus request is dropped once none are. */
let mountedSections = 0;

/** The OpenAI key and the voice Dingus speaks in. */
export function OracleVoiceSettings({
  disabled,
  config,
  onChange,
}: {
  disabled: boolean;
  config: OracleVoiceConfig;
  onChange: (config: OracleVoiceConfig) => void;
}) {
  const assistant = useAssistantName();
  const status = useVoiceStatus();
  const save = useDispatch();
  const remove = useDispatch();
  const [key, setKey] = useState("");
  const [sampling, setSampling] = useState<string | null>(null);
  const [sampleError, setSampleError] = useState<unknown>(null);
  const saved = status.data?.key === "saved";
  const voices = status.data?.voices ?? [];
  const voice = status.data?.voice ?? null;
  const section = useRef<HTMLDivElement>(null);
  const keyInput = useRef<HTMLInputElement>(null);
  const focusRequest = useSettingsFocus();
  const loaded = status.data !== undefined;

  // Sent here from a mic click without a key: show the section and put the cursor in the key.
  // Disabled only lasts until Dingus's agent tools first load or a save finishes, so it waits
  // for that and the status; leaving Settings first drops the request (below).
  useEffect(() => {
    if (focusRequest !== "openai-key" || !loaded || disabled) return;
    section.current?.scrollIntoView({ block: "center" });
    keyInput.current?.focus({ preventScroll: true });
    clearSettingsFocus();
  }, [focusRequest, loaded, disabled]);

  // Leaving Settings before the request is handled drops it too. Deferred so StrictMode's
  // remount, or the section moving between parents, doesn't count as leaving.
  useEffect(() => {
    mountedSections += 1;
    return () => {
      mountedSections -= 1;
      queueMicrotask(() => {
        if (mountedSections === 0) clearSettingsFocus();
      });
    };
  }, []);

  const submit = () => {
    const trimmed = key.trim();
    if (trimmed === "" || save.isPending) return;
    save.mutate(
      { type: "set_open_ai_key", key: trimmed },
      {
        onSuccess: () => {
          setKey("");
        },
      },
    );
  };

  return (
    <div ref={section} className="flex flex-col gap-2 border-t border-[var(--border)] pt-3">
      <div className="flex items-center gap-2">
        <MicrophoneIcon className="text-[var(--text-muted)]" />
        <span className="text-sm font-medium">Voice</span>
      </div>
      <p className="text-xs text-[var(--text-muted)]">
        Talk to {assistant} and hear the answers aloud. OpenAI does the hearing and speaking, so
        voice needs a key.
      </p>
      <Field label="OpenAI API key">
        {saved ? (
          <div className="flex items-center gap-2">
            <span className="text-[var(--text-muted)]">Saved</span>
            <Button
              size="standard"
              variant="outline"
              loading={remove.isPending}
              disabled={disabled}
              onClick={() => {
                remove.mutate({ type: "clear_open_ai_key" });
              }}
            >
              Remove
            </Button>
          </div>
        ) : (
          <div className="flex items-center gap-2">
            <TextInput
              ref={keyInput}
              size="large"
              fill
              type="password"
              label="OpenAI API key"
              placeholder="sk-…"
              value={key}
              autoComplete="off"
              noAutoCorrect
              disabled={disabled || save.isPending}
              onChange={setKey}
              onSubmit={submit}
            />
            <Button
              size="standard"
              variant="solid"
              loading={save.isPending}
              disabled={disabled || key.trim() === ""}
              onClick={submit}
            >
              Save
            </Button>
          </div>
        )}
      </Field>
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
      {remove.isError && <ErrorNotice error={apiErrorOf(remove.error)} />}
      {status.isError && <ErrorNotice error={apiErrorOf(status.error)} />}
      <p className="text-xs text-[var(--text-muted)]">
        Used only for {assistant}'s voice. Stored in your Keychain.{" "}
        <Button
          variant="link"
          onClick={() => {
            void backend.openUrl(KEYS_PAGE);
          }}
        >
          Get a key at platform.openai.com
        </Button>
      </p>
      <div className="flex items-end gap-2">
        <Field label="Voice" className="min-w-[200px] flex-1">
          <Select
            size="large"
            fill
            label="Voice"
            value={voice ?? ""}
            disabled={disabled || !saved || voice === null}
            options={voices.map((name) => ({
              value: name,
              label: voiceLabel(name),
            }))}
            onChange={(voice) => {
              onChange({ ...config, voice });
            }}
          />
        </Field>
        <Button
          size="large"
          variant="outline"
          title="Play a sample"
          disabled={disabled || !saved || voice === null || sampling !== null}
          loading={sampling !== null && sampling === voice}
          onClick={() => {
            if (voice === null) return;
            setSampling(voice);
            setSampleError(null);
            void playVoiceSample(voice, config)
              .catch((error: unknown) => {
                setSampleError(error);
              })
              .finally(() => {
                setSampling(null);
              });
          }}
        >
          <span aria-hidden="true">▶</span>
          <span className="sr-only">Play a sample of {voice ?? "the voice"}</span>
        </Button>
      </div>
      {config.voice !== null && voice !== null && !voices.includes(config.voice) && (
        <p className="text-xs text-[var(--text-muted)]">
          {voiceLabel(config.voice)} is unavailable. {assistant} uses {voiceLabel(voice)} until you
          choose another voice.
        </p>
      )}
      <Field label="Voice volume">
        <Slider
          label="Voice volume"
          min={0}
          max={100}
          step={5}
          value={config.volumePercent}
          format={(volume) => `${String(volume)}%`}
          disabled={disabled || !saved}
          onChange={(volumePercent) => {
            onChange({ ...config, volumePercent });
          }}
        />
      </Field>
      <Field label="Speaking speed">
        <Slider
          label="Speaking speed"
          min={75}
          max={150}
          step={5}
          value={config.speedPercent}
          format={(speed) => `${String(speed / 100)}×`}
          disabled={disabled || !saved}
          onChange={(speedPercent) => {
            onChange({ ...config, speedPercent });
          }}
        />
      </Field>
      <Field label="Pause before sending">
        <Select
          size="large"
          fill
          label="Pause before sending"
          value={config.pause}
          disabled={disabled || !saved}
          options={PAUSE_CHOICES.map((value) => ({
            value,
            label: PAUSE_LABELS[value],
          }))}
          onChange={(value) => {
            const pause = PAUSE_CHOICES.find((candidate) => candidate === value);
            if (pause === undefined) return;
            onChange({ ...config, pause });
          }}
        />
      </Field>
      <p className="text-xs text-[var(--text-muted)]">{pauseSummary(config.pause)}</p>
      {sampleError !== null && <ErrorNotice error={apiErrorOf(sampleError)} />}
      <p className="text-xs text-[var(--text-muted)]">
        Click the mic in {assistant}'s chat to talk. What you say and what {assistant} says aloud go
        to OpenAI; nothing is recorded.
      </p>
    </div>
  );
}
