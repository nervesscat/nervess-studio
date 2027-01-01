import { Icon } from "./Icon";

export interface DialogCloseProps {
  onClose: () => void;
  title?: string;
  disabled?: boolean;
  autoFocus?: boolean;
}

/** The button at the end of a dialog's head: the same icon, place and name in every dialog. */
export function DialogClose({ onClose, title = "Close (Esc)", disabled, autoFocus }: DialogCloseProps) {
  return (
    <button className="icon-btn dlg-close" title={title} aria-label="Close" disabled={disabled} autoFocus={autoFocus} onClick={onClose}>
      <Icon name="close" size={12} />
    </button>
  );
}
