import { useEffect, useState } from "react";

import { SKIN_BLEED, type CustomSkin, type DingusMood } from "../lib/dingus/skin";
import { Dingus } from "./Dingus";
import { Notice } from "./Notice";

const SIZE = 56;

/** Every mood and reaction a skin shows, side by side. */
const TILES: readonly {
  label: string;
  mood: DingusMood;
  size?: number;
  /** How often, in ms, it's pointed at (spun) or clicked (bounced). */
  spinEvery?: number;
  clickEvery?: number;
  picture?: true;
}[] = [
  { label: "Idle", mood: "idle" },
  { label: "Thinking", mood: "thinking" },
  { label: "Calling", mood: "calling" },
  { label: "Pointed at", mood: "idle", spinEvery: 2600 },
  { label: "Clicked", mood: "idle", clickEvery: 1600 },
  { label: "Sidebar size", mood: "calling", size: 20 },
  { label: "Without WebGL", mood: "idle", picture: true },
];

/** A count that goes up every `ms`, or stays at 0 without one. */
function useTicks(ms: number | undefined) {
  const [ticks, setTicks] = useState(0);
  useEffect(() => {
    if (ms === undefined) return;
    const timer = window.setInterval(() => {
      setTicks((count) => count + 1);
    }, ms);
    return () => {
      window.clearInterval(timer);
    };
  }, [ms]);
  return ticks;
}

function Tile({
  skin,
  tile,
  onFailed,
}: {
  skin: CustomSkin;
  tile: (typeof TILES)[number];
  onFailed: (detail: string) => void;
}) {
  const spins = useTicks(tile.spinEvery);
  const clicks = useTicks(tile.clickEvery);
  const size = tile.size ?? SIZE;
  return (
    <figure className="m-0 flex flex-col items-center gap-1.5">
      <div
        className="grid place-items-center rounded-[var(--radius)] bg-[var(--surface-muted)]"
        style={{ width: SIZE * SKIN_BLEED + 8, height: SIZE * SKIN_BLEED + 8 }}
      >
        {tile.picture === true ? (
          <img src={skin.picture} alt="" width={SIZE * SKIN_BLEED} height={SIZE * SKIN_BLEED} />
        ) : (
          <Dingus
            size={size}
            mood={tile.mood}
            spins={spins}
            clicks={clicks}
            skin={skin}
            fallback={false}
            onSkinFailed={onFailed}
          />
        )}
      </div>
      <figcaption className="text-xs text-[var(--text-muted)]">{tile.label}</figcaption>
    </figure>
  );
}

/** A skin in every mood and reaction, at a sidebar's size, and as its still picture. */
export function SkinPreview({ skin }: { skin: CustomSkin }) {
  const [failure, setFailure] = useState<string | null>(null);
  return (
    <div className="flex flex-col gap-2">
      {failure !== null && (
        <Notice tone="danger">
          <p>The preview stopped: {failure}</p>
        </Notice>
      )}
      <div className="flex flex-wrap gap-3">
        {TILES.map((tile) => (
          <Tile key={tile.label} skin={skin} tile={tile} onFailed={setFailure} />
        ))}
      </div>
    </div>
  );
}
