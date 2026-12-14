#import <UIKit/UIKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

static NSString *const folderKey = @"studio.workspaceBookmark";
static NSURL *activeFolder;
static NSURL *pendingFolder;
static NSData *pendingBookmark;

static void shareFolder(NSURL *url) {
    NSString *path = url.path;
    if (url && ![url.lastPathComponent isEqualToString:@"Proxmark Studio"]) {
        path = [url URLByAppendingPathComponent:@"Proxmark Studio"].path;
    }
    [NSUserDefaults.standardUserDefaults registerDefaults:@{@"studio.activeOutputFolder": path ?: @""}];
}

const char *studio_pending_folder(void) {
    return pendingFolder.fileSystemRepresentation;
}

void studio_finish_folder(int commit) {
    if (commit) {
        [activeFolder stopAccessingSecurityScopedResource];
        activeFolder = pendingFolder;
        if (pendingBookmark) {
            [NSUserDefaults.standardUserDefaults setObject:pendingBookmark forKey:folderKey];
        } else {
            [NSUserDefaults.standardUserDefaults removeObjectForKey:folderKey];
        }
        shareFolder(activeFolder);
    } else {
        [pendingFolder stopAccessingSecurityScopedResource];
    }
    pendingFolder = nil;
    pendingBookmark = nil;
}

// Keep the sandbox extension alive while the client and Files use this folder.
const char *studio_workspace(void) {
    NSData *bookmark = [NSUserDefaults.standardUserDefaults dataForKey:folderKey];
    if (!bookmark) return NULL;
    BOOL stale = NO;
    NSURL *url = [NSURL URLByResolvingBookmarkData:bookmark options:NSURLBookmarkResolutionWithoutUI
        relativeToURL:nil bookmarkDataIsStale:&stale error:nil];
    if (![url startAccessingSecurityScopedResource]) return NULL;
    activeFolder = url;
    if (stale) {
        NSData *fresh = [url bookmarkDataWithOptions:NSURLBookmarkCreationMinimalBookmark
            includingResourceValuesForKeys:nil relativeToURL:nil error:nil];
        if (fresh) [NSUserDefaults.standardUserDefaults setObject:fresh forKey:folderKey];
    }
    shareFolder(url);
    return activeFolder.fileSystemRepresentation;
}

@interface StudioFolderPicker : NSObject <UIDocumentPickerDelegate>
@property(nonatomic, strong) dispatch_semaphore_t finished;
@property(nonatomic) int result;
@end

@implementation StudioFolderPicker
- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)controller {
    self.result = 0;
    dispatch_semaphore_signal(self.finished);
}
- (void)documentPicker:(UIDocumentPickerViewController *)controller didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    NSURL *url = urls.firstObject;
    if ([url startAccessingSecurityScopedResource]) {
        NSData *bookmark = [url bookmarkDataWithOptions:NSURLBookmarkCreationMinimalBookmark
            includingResourceValuesForKeys:nil relativeToURL:nil error:nil];
        if (bookmark && [NSFileManager.defaultManager isWritableFileAtPath:url.path]) {
            pendingFolder = url;
            pendingBookmark = bookmark;
            self.result = 1;
        } else {
            [url stopAccessingSecurityScopedResource];
        }
    }
    dispatch_semaphore_signal(self.finished);
}
@end

// Called only from a blocking worker. UIKit presentation stays on the main queue.
int studio_pick_workspace(int reset) {
    if (reset) {
        return 1;
    }
    StudioFolderPicker *delegate = [StudioFolderPicker new];
    delegate.finished = dispatch_semaphore_create(0);
    delegate.result = -1;
    dispatch_async(dispatch_get_main_queue(), ^{
        for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
            if (![scene isKindOfClass:UIWindowScene.class] ||
                scene.activationState != UISceneActivationStateForegroundActive) continue;
            for (UIWindow *window in ((UIWindowScene *)scene).windows) {
                UIViewController *root = window.rootViewController;
                if (!window.isKeyWindow || !root || root.presentedViewController) continue;
                UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc]
                    initForOpeningContentTypes:@[UTTypeFolder] asCopy:NO];
                picker.modalPresentationStyle = UIModalPresentationFullScreen;
                picker.delegate = delegate;
                [root presentViewController:picker animated:YES completion:nil];
                return;
            }
        }
        dispatch_semaphore_signal(delegate.finished);
    });
    dispatch_semaphore_wait(delegate.finished, DISPATCH_TIME_FOREVER);
    return delegate.result;
}
