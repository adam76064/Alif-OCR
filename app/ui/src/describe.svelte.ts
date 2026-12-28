// Asks the person what a picture shows, for people who cannot see it.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Description } from "./book/schema.ts";

type Question = {
  /** Where the picture is. */
  picture: string;
  now: Description | null;
  /** How many more pictures are asked about after this one. */
  left?: number;
};
type Answer = { description: Description | null } | "later" | null;

export const asked = $state<{ now: (Question & { answer: (a: Answer) => void }) | null }>({ now: null });

/**
 * What was suggested and neither accepted nor changed yet, by the address of the picture. It is never kept in the
 * book, so it cannot get into a file, and it is forgotten when the app is closed.
 */
export const waiting = new Map<string, string>();

/** How much of a model has come, in percent, and whether pictures may be sent to the AI service. */
export const model = $state({ coming: null as number | null, maySend: false });
listen<number>("describer", ({ payload }) => {
  if (model.coming !== null) model.coming = payload;
});

/** Fetches a model. The person has agreed. It goes on when the question is closed. */
export async function fetchModel(describer: string) {
  model.coming = 0;
  try {
    await invoke("fetch_describer", { describer });
  } finally {
    model.coming = null;
  }
}

/** Shows the question and waits. Without an answer nothing is to be changed. */
export const ask = (question: Question) =>
  new Promise<Answer>((done) => {
    asked.now?.answer(null);
    asked.now = {
      ...question,
      answer: (a) => {
        asked.now = null;
        done(a);
      },
    };
  });
