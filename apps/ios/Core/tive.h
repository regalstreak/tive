// The core, written in Rust and shared with the other apps. See `crates/tive-mobile/src/apple.rs`.
#pragma once

void tive_start(const char *folder, const char *name, void (*told)(const char *));
char *tive_call(const char *call);
void tive_free(char *answer);
