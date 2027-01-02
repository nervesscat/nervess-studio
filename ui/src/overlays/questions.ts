import { create } from "zustand";

/** A question in the studio's own window: a text to type, or a yes or no. */
export interface Question {
  /** What is asked, as a whole sentence or a field's name. */
  title: string;
  /** The button that says yes: a verb ("Rename", "Remove"). */
  action: string;
  /** The text to start from; without it the question is a yes or no. */
  value?: string;
  /** A second way to go on, beside the first ("Don't save"): answers `OTHER`. */
  other?: string;
  /** One line under the title. */
  hint?: string;
  /** The answer cannot be undone, or takes something away. */
  danger?: boolean;
  /** Does what was asked with the typed text. What it throws is shown under the text, which stays. */
  attempt?: (text: string) => unknown;
}

/** The answer of a question's second button. */
export const OTHER = "other";

interface AskState {
  question: (Question & { answer: (text: string | null) => void }) | null;
}

export const useAsk = create<AskState>(() => ({ question: null }));

function open(q: Question): Promise<string | null> {
  return new Promise((resolve) => {
    // A second question takes the place of the first, which counts as cancelled.
    useAsk.getState().question?.answer(null);
    useAsk.setState({
      question: {
        ...q,
        answer: (text) => {
          useAsk.setState({ question: null });
          resolve(text);
        },
      },
    });
  });
}

/**
 * Asks for a text; null when cancelled. The studio keeps running meanwhile: a browser prompt
 * freezes the playhead and the meters. With `attempt`, the question closes only once that worked.
 */
export const askText = (title: string, value: string, action: string, hint?: string, attempt?: Question["attempt"]): Promise<string | null> => open({ title, value, action, hint, attempt });

/** Asks for a yes or no. */
export const askConfirm = async (title: string, action: string, opts: { hint?: string; danger?: boolean } = {}): Promise<boolean> =>
  (await open({ title, action, ...opts })) !== null;

/** Asks which of two ways to go on: "yes" for the first, "other" for the second, null when cancelled. */
export const askWhich = async (title: string, action: string, other: string, hint?: string): Promise<"yes" | "other" | null> => {
  const a = await open({ title, action, other, hint });
  return a === null ? null : a === OTHER ? "other" : "yes";
};
