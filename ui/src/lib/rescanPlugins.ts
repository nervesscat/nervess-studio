import { api } from "../api/client";
import { errorText, toast } from "../overlays/toasts";

/** What a look in the plugin folders found, in words. */
export const rescanText = (found: readonly string[]): string =>
  found.length === 0
    ? "No new plugins found."
    : `Found ${found.length === 1 ? "" : `${found.length} new plugins: `}${found.slice(0, 4).join(", ")}${found.length > 4 ? "…" : ""}.`;

/** Looks in the plugin folders again. The device lists follow by themselves (the studio says so). */
export async function rescanPlugins() {
  try {
    const { new: found } = await api.plugins.rescan();
    toast(rescanText(found), found.length ? "success" : "info");
  } catch (e) {
    toast(`The plugins could not be read: ${errorText(e)}`, "error");
  }
}
