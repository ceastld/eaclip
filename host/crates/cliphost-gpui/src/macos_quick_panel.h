#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Main thread only. Events carry absolute zero-based indices. The callback
// may close or replace the panel synchronously, including on selection.
typedef void (*ECQuickPanelEvent)(uint64_t session, uint32_t action, uint32_t index);
enum {
    ECQuickPanelChanged = 1,
    ECQuickPanelConfirm = 2,
    ECQuickPanelCancel = 3,
    ECQuickPanelPin = 4,
    ECQuickPanelOpenLink = 5,
    ECQuickPanelPreviewFile = 6,
    ECQuickPanelHideFile = 7,
    ECQuickPanelReveal = 8,
};

// Fixed slot values shared with MacQuickSession::row_actions.
enum { ECQuickRowNone, ECQuickRowPin, ECQuickRowLink, ECQuickRowReveal };
// Slots are 1-based. A release must still match the armed, painted action.
uint32_t ec_quick_panel_action(uint64_t session, uint32_t index, uint32_t slot, bool arm);

bool ec_quick_panel_show(uint64_t session, const uint8_t *json, size_t len,
                         bool english, bool paste, ECQuickPanelEvent event);
bool ec_quick_panel_select(uint64_t session, uint32_t index);
// Main thread only. Masks use at most nine bits relative to the first
// visible row. A zero revision means the viewport is no longer available.
uint64_t ec_quick_panel_rows(uint64_t session, uint32_t *first, uint16_t *visible, uint16_t *loaded);
bool ec_quick_panel_row(uint64_t session, uint64_t revision, uint32_t index,
                        uint32_t width, uint32_t height, const uint8_t *rgba, size_t len);
void ec_quick_panel_language(uint64_t session, bool english);
bool ec_quick_panel_contains_pointer(uint64_t session);
void ec_quick_panel_image(uint64_t session, uint32_t index, const uint8_t *png, size_t len);
// Only for a user-expanded file row. Borrowed unpremultiplied RGBA or NULL
// to revoke this preview without changing the file selection.
void ec_quick_panel_file(uint64_t session, uint32_t index, uint32_t width, uint32_t height,
                         const uint8_t *rgba, size_t len);
// Session zero retires the tool in whichever gesture is currently visible.
void ec_quick_panel_disable_pin(uint64_t session);
void ec_quick_panel_rich(uint64_t session, uint32_t index, const uint8_t *runs, size_t len);
// Text is borrowed for this call. The page callback carries no pointers to
// Rust data and requests a preview only, never a new row or an action.
typedef bool (*ECQuickTextRequest)(uint64_t session, uint32_t index, size_t page);
void ec_quick_panel_text(uint64_t session, uint32_t index, size_t page, size_t pages,
                         const uint8_t *text, size_t len, ECQuickTextRequest request);
void ec_quick_panel_close(uint64_t session);

#ifdef __cplusplus
}
#endif
