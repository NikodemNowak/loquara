/** Copies text, reporting every refusal with the same code the backend uses. */
export async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch (error) {
    throw `[clipboard_failed] ${error}`;
  }
}
