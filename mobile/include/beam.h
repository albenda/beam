// The Beam engine, as the iPhone app sees it. Every string is UTF-8.
#ifndef BEAM_H
#define BEAM_H

/// Called on a background thread with one JSON message: {"type": …, "data": …}.
/// The text is only valid during the call.
typedef void (*beam_listener)(void *context, const char *json);

/// Starts the engine. Only the first call does anything. `setup` is JSON:
/// {"config_dir", "download_dir", "name", "kind": "iphone" | "ipad", "language": "en" | "he"}.
/// Returns 0, or 1 if it could not start. `context` must stay valid until the app ends.
int beam_start(const char *setup, beam_listener listener, void *context);

/// Runs one JSON command (see `Command` in mobile/src/lib.rs) and returns a JSON answer:
/// {"ok": true} or {"ok": false, "error": "code"}. Free the answer with beam_free.
char *beam_call(const char *command);

void beam_free(char *text);

#endif
