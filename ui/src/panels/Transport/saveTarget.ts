// Where "Save as" will write, worked out the way the studio does (studio-server's `resolve` and
// studio-files' `with_extension`), so the dialog can tell when a name is another project's file.
// Pure.

import type { FileEntry } from "../../api/types";

const isAbsolute = (p: string) => p.startsWith("/") || /^[A-Za-z]:[\\/]/.test(p) || p.startsWith("\\\\");

/** The file `target` names: absolute as given, else inside `projectsDir`; `.nervess` added when it has no extension. */
export function saveTarget(projectsDir: string, target: string): string {
  const t = target.trim();
  const sep = projectsDir.includes("\\") && !projectsDir.includes("/") ? "\\" : "/";
  const full = isAbsolute(t) || !projectsDir ? t : `${projectsDir.replace(/[\\/]+$/, "")}${sep}${t}`;
  const base = full.split(/[\\/]/).pop() ?? "";
  const dot = base.lastIndexOf(".");
  return dot > 0 ? full : `${full}.nervess`;
}

/** The recent project that saving to `target` would replace, if it is not the open project's own file. */
export function replaces(recent: readonly FileEntry[], projectsDir: string, target: string, current: string | null): FileEntry | null {
  const path = saveTarget(projectsDir, target);
  if (path === current) return null;
  return recent.find((f) => f.path === path) ?? null;
}
