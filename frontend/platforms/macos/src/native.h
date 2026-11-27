#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <unistd.h>

typedef struct {
    double x, y, width;
} WRBounds;

typedef struct {
    uint8_t *bytes;
    size_t length;
} WRBytes;

enum { WRUnavailable = 1, WRStale, WRUnsupported, WRWriteUnknown, WRProtected };

intptr_t wr_frontmost(void);
uint64_t wr_activation_epoch(void);
bool wr_bounds(CGPoint position, CGSize size, WRBounds *out);
bool wr_bytes(NSData *data, size_t limit, WRBytes *out);
