/**
 * Matches server `ClipSourceProcessNameNormalizer.Normalize` for display keys.
 */
export function normalizeClipSourceProcessExeName(processName: string): string {
  const trimmed = processName.trim();
  if (!trimmed) {
    return "";
  }
  return trimmed.toLowerCase().endsWith(".exe") ? trimmed : `${trimmed}.exe`;
}
