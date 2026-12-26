// Talking to Dingus: turns the mic into 20 ms frames, each with its loudness
// and its samples at 24 kHz (what live transcription takes), for turn detection
// and transcription. Runs on the audio thread; nothing leaves the page except
// through the port.

const TARGET_RATE = 24000;
const FRAME_SECONDS = 0.02;

class VoiceCapture extends AudioWorkletProcessor {
  constructor() {
    super();
    // `sampleRate` is the context's rate, a global on the audio thread.
    this.step = sampleRate / TARGET_RATE;
    this.position = 0;
    this.previous = 0;
    this.frameLength = Math.round(TARGET_RATE * FRAME_SECONDS);
    this.frame = new Float32Array(this.frameLength);
    this.filled = 0;
    this.squares = 0;
    this.counted = 0;
  }

  process(inputs) {
    const channel = inputs[0] && inputs[0][0];
    if (!channel) return true;
    for (let i = 0; i < channel.length; i++) {
      const sample = channel[i];
      this.squares += sample * sample;
      this.counted += 1;
      // Linear resampling: emit every `step` input samples, between this one and the last.
      while (this.position <= 1) {
        const value = this.previous + (sample - this.previous) * this.position;
        this.frame[this.filled] = value;
        this.filled += 1;
        if (this.filled === this.frameLength) this.flush();
        this.position += this.step;
      }
      this.position -= 1;
      this.previous = sample;
    }
    return true;
  }

  flush() {
    const rms = Math.sqrt(this.squares / Math.max(1, this.counted));
    const samples = this.frame;
    this.port.postMessage({ rms, samples }, [samples.buffer]);
    this.frame = new Float32Array(this.frameLength);
    this.filled = 0;
    this.squares = 0;
    this.counted = 0;
  }
}

registerProcessor("voice-capture", VoiceCapture);
