export function fileSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`;
  return bytes < 1_000_000 ? `${Math.round(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** The kinds mandalia shows as they are. Anything else is a file to download. */
export const isPicture = (type: string): boolean => ["image/png", "image/jpeg", "image/gif", "image/webp"].includes(type);
