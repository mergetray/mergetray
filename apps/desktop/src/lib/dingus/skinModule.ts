/**
 * Loads a skin's module in its worker. The module becomes a `blob:` URL the
 * worker made itself, the only kind of script its content security policy lets
 * it load besides its own bundle (`skin-worker-csp.txt`).
 */
export async function importSkinModule(source: string): Promise<unknown> {
  const url = URL.createObjectURL(new Blob([source], { type: "text/javascript" }));
  try {
    const loaded: unknown = await import(/* @vite-ignore */ url);
    return loaded;
  } finally {
    URL.revokeObjectURL(url);
  }
}
