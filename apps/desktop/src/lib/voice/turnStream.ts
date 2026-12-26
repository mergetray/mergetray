/**
 * One turn's live hearing: opened when the person starts talking, fed their audio as they
 * talk, then committed (their words come back) or dropped. Audio only goes out while a
 * turn is open.
 */
import type { HearingEvent } from "../../bindings/HearingEvent";
import { encodePcm, joinSamples, LISTEN_SAMPLE_RATE } from "./pcm";

/** What a turn needs from the core. */
export interface HearingDependencies {
  listen(onEvent: (event: HearingEvent) => void): Promise<number>;
  hear(token: number, pcm: string): Promise<void>;
  endListening(token: number, commit: boolean): Promise<void>;
}

/** Audio goes out about every 100 ms, not every 20 ms frame. */
const BATCH_SAMPLES = LISTEN_SAMPLE_RATE / 10;

export class TurnStream {
  /** The words so far, while they talk. */
  words = "";
  /** What they said, once committed; "" if dropped. Rejects with the service's error. */
  readonly heard: Promise<string>;

  private readonly deps: HearingDependencies;
  private token: number | null = null;
  /** Audio waiting for the hearing to open, or for the next batch. */
  private waiting: Float32Array[] = [];
  private waitingSamples = 0;
  /** The audio sent so far, settled once the core has all of it. */
  private sending: Promise<void> = Promise.resolve();
  private committed = false;
  private dropped = false;
  private resolve: (text: string) => void = () => undefined;
  private reject: (error: unknown) => void = () => undefined;

  constructor(deps: HearingDependencies, onWords: (words: string) => void) {
    this.deps = deps;
    this.heard = new Promise<string>((resolve, reject) => {
      this.resolve = resolve;
      this.reject = reject;
    });
    // Whoever awaits `heard` handles its error; a dropped turn has nobody awaiting it.
    this.heard.catch(() => undefined);
    deps
      .listen((event) => {
        switch (event.type) {
          case "words":
            this.words = event.text;
            onWords(event.text);
            return;
          case "heard":
            this.resolve(event.text);
            return;
          case "error":
            this.reject(new Error(event.detail));
            return;
        }
      })
      .then((token) => {
        if (this.dropped) {
          void deps.endListening(token, false).catch(() => undefined);
          return;
        }
        this.token = token;
        this.send();
        if (this.committed) this.end(true);
      })
      .catch((error: unknown) => {
        this.reject(error);
      });
  }

  /** More of what they're saying. */
  push(samples: Float32Array): void {
    if (this.committed || this.dropped) return;
    this.waiting.push(samples);
    this.waitingSamples += samples.length;
    if (this.waitingSamples >= BATCH_SAMPLES) this.send();
  }

  /** They finished: hear what they said. */
  commit(): void {
    if (this.committed || this.dropped) return;
    this.committed = true;
    this.send();
    this.end(true);
  }

  /** Not words after all (a cough, or typing): hang up and hear nothing. */
  drop(): void {
    if (this.dropped) return;
    this.dropped = true;
    this.waiting = [];
    this.end(false);
    this.resolve("");
  }

  private send() {
    if (this.token === null || this.waiting.length === 0) return;
    const token = this.token;
    const pcm = encodePcm(joinSamples(this.waiting));
    this.waiting = [];
    this.waitingSamples = 0;
    // Each call runs on its own thread in the core, so each waits for the one before.
    // A failed hearing reports itself as an error event; late audio just goes nowhere.
    // Audio still waiting when the turn is dropped isn't sent at all.
    this.sending = this.sending
      .then(() => (this.dropped ? undefined : this.deps.hear(token, pcm)))
      .catch(() => undefined);
  }

  private end(commit: boolean) {
    if (this.token === null) return;
    const token = this.token;
    if (!commit) {
      // Dropped: nothing more is heard, so there's nothing to wait for.
      void this.deps.endListening(token, false).catch(() => undefined);
      return;
    }
    // The commit goes after the last audio, its tail included.
    const committing = this.sending.then(() => this.deps.endListening(token, true));
    void committing.catch((error: unknown) => {
      this.reject(error);
    });
  }
}
