/** Whether the person asked for less motion. The style sheet stops CSS motion by itself; script asks here. */
export const still = (): boolean => matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Plays a short movement from script. Resolves at once when nothing should move. */
export async function move(element: Element, frames: Keyframe[], ms = 180): Promise<void> {
  if (still()) return;
  // A movement that is cut short by the next one is not an error.
  await element.animate(frames, { duration: ms, easing: "ease" }).finished.catch(() => undefined);
}
