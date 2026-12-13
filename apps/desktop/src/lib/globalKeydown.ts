export function listenForGlobalKeydown(
  target: Window | Document,
  handler: (event: KeyboardEvent) => void,
  capture: boolean,
): () => void {
  const listener = (event: Event) => {
    if (event instanceof KeyboardEvent) handler(event);
  };
  target.addEventListener("keydown", listener, capture);
  return () => {
    target.removeEventListener("keydown", listener, capture);
  };
}
