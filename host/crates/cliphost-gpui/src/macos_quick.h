#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// The AppKit main thread owns the entire gesture. The callback takes
// ownership of any +1 paste target, including on rejection.
enum { ECQuickStart=1, ECQuickCancel, ECQuickRemember, ECQuickPreview,
       ECQuickCopy, ECQuickPaste, ECQuickArm, ECQuickDelete, ECQuickPin, ECQuickOpenLink,
       ECQuickPreviewFile, ECQuickHideFile, ECQuickReveal };
typedef bool (*ECQuickSend)(uint64_t session, uint32_t action, uint32_t index,
                            int64_t clipboardVersion, uint64_t queueToken, void *target);
// Low to high bytes are delete, queue, previous, next, primary, secondary (single-key VK).
// High word is the cancellation generation. UINT64_MAX indicates busy.
typedef uint64_t (*ECQuickKeys)(void);
void ec_quick_install(ECQuickSend send, ECQuickKeys keys, bool english);
bool ec_quick_check_key(uint8_t vk);
uint8_t ec_quick_record_letter(void);
void ec_quick_language(bool english);
bool ec_quick_link_current(uint64_t session, uint32_t index, int64_t version);
bool ec_quick_enable(bool enabled);
void ec_quick_copy(void);
void ec_quick_interrupt(void);
void ec_quick_queue_sync(uint64_t token, uint32_t next, uint32_t total, bool busy);
void ec_quick_queue_action(uint64_t token, bool cancel, void *target);
void ec_quick_ready(uint64_t session, const uint8_t *bytes, size_t length,
                    uint32_t count, uint32_t selected, bool canArm, bool canDelete, uint64_t keySnapshot);
void ec_quick_finish(uint64_t session, const uint8_t *error, size_t length);
