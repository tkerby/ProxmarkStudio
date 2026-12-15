#import <UIKit/UIKit.h>

// Tauri calls these from a blocking worker. UIKit owns the main thread.
char *studio_read_clipboard(void) {
    __block char *text = NULL;
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSString *value = UIPasteboard.generalPasteboard.string;
        if (value) text = strdup(value.UTF8String);
    });
    return text;
}

void studio_write_clipboard(const char *text) {
    dispatch_sync(dispatch_get_main_queue(), ^{
        UIPasteboard.generalPasteboard.string = [NSString stringWithUTF8String:text];
    });
}

void studio_free_clipboard(char *text) {
    free(text);
}
