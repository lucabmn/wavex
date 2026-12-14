#import <Foundation/Foundation.h>
#import <ServiceManagement/ServiceManagement.h>

// -1 for an unavailable bundle, 0 absent, 1 enabled, 2 needs approval.
// Read-only unless the user explicitly requested a change (0 or 1).
int wavex_login_item(int request) {
    @autoreleasepool {
        if (@available(macOS 13.0, *)) {
            NSBundle *bundle = NSBundle.mainBundle;
            if (![bundle.bundleIdentifier isEqualToString:@"codes.wavex.app"]) return -1;
            NSString *path = bundle.bundlePath;
            if (![path hasPrefix:@"/Applications/"] &&
                ![path hasPrefix:[NSHomeDirectory() stringByAppendingString:@"/Applications/"]]) return -1;
            NSURL *url = [bundle.bundleURL URLByAppendingPathComponent:@"Contents/Library/LoginItems/Wavex Login.app"];
            if (![[NSBundle bundleWithURL:url].bundleIdentifier isEqualToString:@"codes.wavex.app.login"]) return -1;
            SMAppService *service = [SMAppService loginItemServiceWithIdentifier:@"codes.wavex.app.login"];
            if (request == 1 && service.status == SMAppServiceStatusNotRegistered) {
                if (![service registerAndReturnError:NULL]) return -1;
            } else if (request == 0 && service.status == SMAppServiceStatusEnabled) {
                if (![service unregisterAndReturnError:NULL]) return -1;
            }
            switch (service.status) {
                case SMAppServiceStatusEnabled: return 1;
                case SMAppServiceStatusNotRegistered: return 0;
                case SMAppServiceStatusRequiresApproval: return 2;
                default: return -1;
            }
        }
        return -1;
    }
}
