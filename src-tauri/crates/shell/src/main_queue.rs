/// Her desktop widgets and wallpaper both wait for AppKit on the main queue.
///
/// # Safety
/// Call off the main thread with a block that can run there and stays
/// alive until this returns.
pub unsafe fn dispatch_main_sync(block: *mut std::ffi::c_void) {
    use std::ffi::c_void;

    #[link(name = "System")]
    extern "C" {
        // dispatch_get_main_queue() is a macro for the main queue's struct.
        static _dispatch_main_q: u8;
        fn dispatch_sync(queue: *mut c_void, block: *mut c_void);
    }

    unsafe {
        let main = &_dispatch_main_q as *const u8 as *mut c_void;
        dispatch_sync(main, block);
    }
}
