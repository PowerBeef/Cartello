// Test-only XPC endpoint. The client cannot supply executable bytes or a ROM.
#import <Foundation/Foundation.h>

@protocol ExecutionProbe
- (void)testWithReply:(void (^)(int))reply;
@end

#ifdef CARTELLO_SERVICE
#ifdef CARTELLO_PLAYER_SERVICE
extern "C" int cartello_run_fixture(void);
static NSURL *fixture;
static int check_blocks(void) {
    int result = cartello_run_fixture();
    if (!fixture || ![NSFileManager.defaultManager removeItemAtURL:fixture error:NULL]) return 97;
    return result;
}
#else
extern int check_blocks(void);
#endif
@interface Worker : NSObject <NSXPCListenerDelegate, ExecutionProbe>
@end
@implementation Worker
- (BOOL)listener:(NSXPCListener *)listener shouldAcceptNewConnection:(NSXPCConnection *)connection {
    connection.exportedInterface = [NSXPCInterface interfaceWithProtocol:@protocol(ExecutionProbe)];
    connection.exportedObject = self;
    [connection resume];
    return YES;
}
- (void)testWithReply:(void (^)(int))reply {
    static dispatch_once_t once;
    static int result = -1;
    dispatch_once(&once, ^{ result = check_blocks(); });
    reply(result);
}
@end

#ifdef CARTELLO_PLAYER_SERVICE
extern "C" int cartello_service(void) {
#else
int main(void) {
#endif
    @autoreleasepool {
#ifdef CARTELLO_PLAYER_SERVICE
        NSFileManager *fm = NSFileManager.defaultManager;
        NSURL *root = [fm.temporaryDirectory URLByAppendingPathComponent:NSUUID.UUID.UUIDString];
        fixture = root;
        NSURL *resources = NSBundle.mainBundle.resourceURL;
        if (![fm createDirectoryAtURL:root withIntermediateDirectories:NO attributes:nil error:NULL] ||
            ![fm changeCurrentDirectoryPath:root.path]) return 92;
        if (![fm createFileAtPath:@".cartello-test" contents:nil attributes:nil]) return 93;
        for (NSString *name in @[@"test.z64", @"pad.bin", @"expected.txt"]) {
            if (![fm copyItemAtURL:[resources URLByAppendingPathComponent:name]
                            toURL:[root URLByAppendingPathComponent:name] error:NULL]) return 94;
        }
        if (setenv("CARTELLO_TEST_DATA", root.fileSystemRepresentation, 1) ||
            setenv("CARTELLO_TEST_METALLIB", [resources URLByAppendingPathComponent:@"probe.metallib"].fileSystemRepresentation, 1) ||
            setenv("CARTELLO_TEST_BEHAVIOR", "90", 1)) return 95;
#endif
        NSXPCListener *listener = NSXPCListener.serviceListener;
        __attribute__((objc_precise_lifetime)) Worker *worker = [Worker new];
        listener.delegate = worker;
        [listener resume];
    }
    return 0;
}
#else
int main(void) {
    @autoreleasepool {
        NSString *name = [NSBundle.mainBundle.bundleIdentifier stringByAppendingString:@".Machine"];
        NSXPCConnection *connection = [[NSXPCConnection alloc] initWithServiceName:name];
        connection.remoteObjectInterface = [NSXPCInterface interfaceWithProtocol:@protocol(ExecutionProbe)];
        [connection resume];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block int outcome = 90;
        id<ExecutionProbe> worker = [connection remoteObjectProxyWithErrorHandler:^(NSError *error) {
            NSLog(@"Execution service failed: %@", error);
            dispatch_semaphore_signal(done);
        }];
        [worker testWithReply:^(int code) {
            outcome = code;
            dispatch_semaphore_signal(done);
        }];
        if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC))) return 91;
        [connection invalidate];
        return outcome;
    }
}
#endif
