// Printing an email: its header and content as a document of their own (the
// webview's own print would print the whole window).  On Linux the backend
// prints it, as WebKitGTK can't print a frame; elsewhere a frame does.

import { api, errorMessage, type MessageSummary } from '$lib/api';
import { printDocument } from '$lib/emailHtml';
import { formatFullDate, senderName } from '$lib/messageHeader';
import { messageStore } from '$lib/stores/messages.svelte';
import { translateStore } from '$lib/stores/translate.svelte';
import { uiStore } from '$lib/stores/ui.svelte';

let frame: HTMLIFrameElement | null = null;

/** Load a print document in a frame out of sight; it prints itself (only the frame) once loaded. */
function printInFrame(html: string) {
  // The last one stays until now: printing can go on after the dialog closes.
  frame?.remove();
  frame = document.createElement('iframe');
  frame.title = 'Print';
  frame.tabIndex = -1;
  frame.setAttribute('aria-hidden', 'true');
  // As the reading pane's frame, plus the print dialog (a "modal").
  frame.setAttribute('sandbox', 'allow-scripts allow-modals');
  // Not `display: none`: a frame without layout prints nothing.
  frame.style.cssText = 'position:fixed;left:-10000px;top:0;width:800px;height:1000px;border:0';
  frame.srcdoc = html;
  document.body.appendChild(frame);
}

/** Print a message as the reading pane shows it (translated, images allowed or not), in its light colours. */
export async function printMessage(m: MessageSummary) {
  try {
    const [body, images, files] = await Promise.all([
      translateStore.bodyFor(m.id) ?? api.getMessageBody(m.id),
      api.getMessageImages(m.id).catch((): Record<string, string> => ({})),
      api.listMessageAttachments(m.id).catch(() => []),
    ]);
    const name = senderName(m);
    const html = printDocument(body, images, {
      subject: m.subject || '(no subject)',
      rows: [
        ['From', name ? `${name} <${m.from_address}>` : m.from_address],
        ['To', m.to_addresses],
        ['Cc', m.cc_addresses],
        ['Date', formatFullDate(m.date)],
        ['Attachments', files.map(f => f.name).join(', ')],
      ],
    }, messageStore.remoteAllowed(m));
    if (!await api.printDocument(html)) printInFrame(html);
  } catch (e) {
    messageStore.actionError = `Couldn't print this email: ${errorMessage(e)}`;
  }
}

/** Ctrl+P: print the open email, if one is on screen. */
export function printOpenMessage() {
  const m = messageStore.selectedMessage;
  const onScreen = uiStore.mode === 'mail' && !uiStore.settingsOpen && uiStore.messageShown
    && !!document.querySelector('[data-email-pane]');
  if (m && onScreen) printMessage(m);
}
