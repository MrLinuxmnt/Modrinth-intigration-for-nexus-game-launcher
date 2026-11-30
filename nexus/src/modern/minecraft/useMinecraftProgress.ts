import * as React from "react";
import { useTauriEvent } from "@/hooks/use-tauri-event";

export interface MinecraftProgress {
  task: string;
  stage: string;
  done: number;
  total: number;
}

/** Live progress of installs/updates/setup, keyed by task id. */
export function useMinecraftProgress(): Record<string, MinecraftProgress> {
  const [map, setMap] = React.useState<Record<string, MinecraftProgress>>({});
  const onProgress = React.useCallback((p: MinecraftProgress) => {
    setMap((m) => ({ ...m, [p.task]: p }));
  }, []);
  useTauriEvent<MinecraftProgress>("minecraft-progress", onProgress);
  return map;
}

export function progressLabel(p: MinecraftProgress | undefined): string | null {
  if (!p) return null;
  if (p.total > 0 && p.done < p.total) {
    if (p.total > 10_000) {
      return `${p.stage} · ${Math.round((p.done / p.total) * 100)} %`;
    }
    return `${p.stage} · ${p.done}/${p.total}`;
  }
  if (p.total === 0 && p.done > 0) return `${p.stage} · ${(p.done / 1_048_576).toFixed(1)} MB`;
  return p.stage;
}

export function progressFraction(p: MinecraftProgress | undefined): number | null {
  if (!p || p.total <= 0) return null;
  return Math.min(1, p.done / p.total);
}
