import { toast } from "../../overlays/toasts";
import { create } from "zustand";
import { api } from "../../api/client";
import type { Device } from "../../api/types";
import { loadUserPresets } from "../../lib/userPresets";
import { FormDialog, type FormDialogProps } from "./FormDialog";
import { parseTags } from "./model";

type Form = Omit<FormDialogProps, "onClose">;

/** The form that saves a device of the song as a preset. */
export function savePresetForm(device: Pick<Device, "id" | "name">, saved: () => Promise<void>): Form {
  return {
    title: `Save ${device.name} as preset`,
    submit: "Save",
    fields: [
      { id: "name", label: "Name", initial: "" },
      { id: "category", label: "Category", placeholder: "Bass, Pad, Lead..." },
      { id: "tags", label: "Tags", placeholder: "comma separated" },
      { id: "overwrite", label: "Replace a preset of the same name", type: "checkbox" },
    ],
    onSubmit: async (v) => {
      await api.presets.save({
        device: device.id,
        name: String(v.name).trim(),
        tags: parseTags(String(v.tags)),
        category: String(v.category).trim(),
        overwrite: !!v.overwrite,
      });
      toast(`Saved the preset “${String(v.name).trim()}”: it is in the presets of ${device.name}`, "success");
      await saved();
    },
  };
}

const useForm = create<{ form: Form | null }>(() => ({ form: null }));

/** Opens that form over the studio, from a device's own menu. */
export const askSavePreset = (device: Pick<Device, "id" | "name">) => useForm.setState({ form: savePresetForm(device, loadUserPresets) });

export function SavePresetHost() {
  const form = useForm((s) => s.form);
  return form && <FormDialog {...form} onClose={() => useForm.setState({ form: null })} />;
}
