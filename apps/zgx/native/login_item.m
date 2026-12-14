#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>
#import <stdlib.h>

// Installed in Wavex.app/Contents/Library/LoginItems. Resolve the enclosing
// app on every launch so renaming it or replacing it in an update works.
int main(void) {
    @autoreleasepool {
        NSURL *app = NSBundle.mainBundle.bundleURL;
        for (int i = 0; i < 4; ++i) app = app.URLByDeletingLastPathComponent;
        NSString *identifier = @"codes.wavex.app";
        if (![[NSBundle bundleWithURL:app].bundleIdentifier isEqualToString:identifier]) return 1;
        if ([NSRunningApplication runningApplicationsWithBundleIdentifier:identifier].count) return 0;

        NSWorkspaceOpenConfiguration *config = NSWorkspaceOpenConfiguration.configuration;
        config.activates = NO;
        config.addsToRecentItems = NO;
        config.arguments = @[@"--background"];
        [NSWorkspace.sharedWorkspace openApplicationAtURL:app configuration:config
            completionHandler:^(NSRunningApplication *running, NSError *error) {
                exit(error ? 1 : 0);
            }];
        // Launch Services owns the main app. Wait only for delivery of the request.
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            exit(1);
        });
        dispatch_main();
    }
}
