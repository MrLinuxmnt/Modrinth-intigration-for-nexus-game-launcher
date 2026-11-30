/** Minecraft instances (Prism Launcher, Modrinth App) live in their own tab. */
export function isMinecraftGame(g: { id: string }): boolean {
  return g.id.startsWith("prism_") || g.id.startsWith("modrinth_");
}

export function isPrismGame(g: { id: string }): boolean {
  return g.id.startsWith("prism_");
}

/**
 * Second line of a Minecraft card: folder name when it differs from the
 * display name (Prism allows several "26.3" instances), then the loader.
 */
export function minecraftCardMeta(g: { name: string; folderPath: string | null; description: string | null }): string {
  const folder = g.folderPath?.split(/[\\/]/).filter(Boolean).pop() ?? "";
  const loader = g.description?.split(" · ")[1] ?? "";
  return [folder && folder !== g.name ? folder : "", loader].filter(Boolean).join(" · ");
}
