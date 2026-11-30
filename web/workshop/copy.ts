import { say } from "./store";

export async function copy(text: string, message: string) {
  try {
    await navigator.clipboard.writeText(text);
    say(message);
  } catch {
    say("Automatisches Kopieren ist hier nicht verfügbar.");
  }
}
