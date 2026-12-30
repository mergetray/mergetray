import { createContext, useContext } from "react";

/** Lets a composer offer the mic. Only Dingus's panel provides one. */
export interface ComposerVoice {
  /** Starts a hands-free conversation. `fromHeight` is the composer's height, so the voice
   *  bar can shrink smoothly out of it. */
  onVoice: (fromHeight: number | null) => void;
  /** The mic is starting or on. */
  active: boolean;
  /** Who the mic talks to: the assistant's name. */
  assistant: string;
}

export const ComposerVoiceContext = createContext<ComposerVoice | null>(null);

export function useComposerVoice(): ComposerVoice | null {
  return useContext(ComposerVoiceContext);
}
