import { toast } from "sonner";

export interface ToastAction {
  label: string;
  run: () => void;
}

/** Shows an error toast; stays open when the user must pick an action (such as a save conflict). */
export function notifyError(text: string, actions?: ToastAction[]) {
  const [primary, secondary] = actions ?? [];
  toast.error(text, {
    duration: primary ? Infinity : 6000,
    action: primary ? { label: primary.label, onClick: primary.run } : undefined,
    cancel: secondary ? { label: secondary.label, onClick: secondary.run } : undefined,
  });
}

/** Shows an info toast, optionally with an action button. */
export function notifyInfo(text: string, actions?: ToastAction[]) {
  const [primary, secondary] = actions ?? [];
  toast.info(text, {
    duration: primary ? 12000 : 3500,
    action: primary ? { label: primary.label, onClick: primary.run } : undefined,
    cancel: secondary ? { label: secondary.label, onClick: secondary.run } : undefined,
  });
}

/** Shows a brief confirmation toast. */
export function notifySuccess(text: string) {
  toast.success(text, { duration: 3000 });
}
