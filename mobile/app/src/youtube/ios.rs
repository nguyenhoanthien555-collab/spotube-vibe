use block2::Block;
use objc2::{
    MainThreadMarker, MainThreadOnly, class, define_class, extern_class, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyObject, Bool, NSObject},
    sel,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSString, NSURL};
use std::io;

#[link(name = "WebKit", kind = "framework")]
#[link(name = "UIKit", kind = "framework")]
unsafe extern "C" {}

extern_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct UIViewController;
);

define_class!(
    // UIViewController owns the view and supplies the standard presentation lifecycle.
    #[unsafe(super = UIViewController)]
    #[thread_kind = MainThreadOnly]
    struct SoraYouTubeController;

    impl SoraYouTubeController {
        #[unsafe(method(closeVideo))]
        fn close_video(&self) {
            // UIKit dismisses the containing navigation controller and releases its view.
            unsafe {
                let _: () = msg_send![self, dismissViewControllerAnimated: Bool::YES,
                    completion: None::<&Block<dyn Fn()>>];
            }
        }
    }
);

pub(super) fn open(id: &str, title: &str) -> io::Result<()> {
    if !super::valid_id(id) {
        return Err(io::Error::other("Địa chỉ YouTube không hợp lệ"));
    }
    let main = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("Cần mở trình phát trên luồng chính"))?;
    let origin = "https://app.soravibe.mobile";
    let base_url = NSURL::URLWithString(&NSString::from_str(origin))
        .ok_or_else(|| io::Error::other("Địa chỉ trình phát không hợp lệ"))?;
    let html = NSString::from_str(&format!(
        r#"<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
        <style>html,body{{margin:0;height:100%;background:#0b0b0d}}
        body{{display:grid;place-items:center}}
        iframe{{border:0;width:100%;min-height:200px;aspect-ratio:16/9}}</style>
        <iframe title="Trình phát YouTube" referrerpolicy="strict-origin-when-cross-origin"
        allow="autoplay;encrypted-media;picture-in-picture"
        src="https://www.youtube.com/embed/{id}?playsinline=1&amp;rel=0&amp;origin={origin}"></iframe>"#
    ));
    let title = NSString::from_str(title);
    let back = NSString::from_str("Quay lại");

    // The main-thread marker and the UIKit selectors keep view creation on the UI thread.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        let window: Option<Retained<AnyObject>> = msg_send![&*app, keyWindow];
        let window = window.ok_or_else(|| io::Error::other("Không tìm thấy cửa sổ Sora"))?;
        let presenter: Option<Retained<UIViewController>> = msg_send![&*window, rootViewController];
        let mut presenter =
            presenter.ok_or_else(|| io::Error::other("Không tìm thấy màn hình Sora"))?;
        while let Some(front) = {
            let current: Option<Retained<UIViewController>> =
                msg_send![&*presenter, presentedViewController];
            current
        } {
            presenter = front;
        }

        let configuration: Retained<AnyObject> = msg_send![class!(WKWebViewConfiguration), new];
        let _: () = msg_send![&*configuration, setAllowsInlineMediaPlayback: Bool::YES];
        let view: Allocated<AnyObject> = msg_send![class!(WKWebView), alloc];
        let view: Retained<AnyObject> =
            msg_send![view, initWithFrame: CGRect::ZERO, configuration: &*configuration];
        let _: Option<Retained<AnyObject>> =
            msg_send![&*view, loadHTMLString: &*html, baseURL: &*base_url];

        let controller: Retained<SoraYouTubeController> =
            msg_send![SoraYouTubeController::alloc(main), init];
        let _: () = msg_send![&*controller, setView: &*view];
        let _: () = msg_send![&*controller, setTitle: &*title];
        let navigation_item: Retained<AnyObject> = msg_send![&*controller, navigationItem];
        let button: Allocated<AnyObject> = msg_send![class!(UIBarButtonItem), alloc];
        let button: Retained<AnyObject> = msg_send![button, initWithTitle: &*back, style: 0isize,
            target: &*controller, action: sel!(closeVideo)];
        let _: () = msg_send![&*navigation_item, setLeftBarButtonItem: &*button];
        let navigation: Allocated<AnyObject> = msg_send![class!(UINavigationController), alloc];
        let navigation: Retained<AnyObject> =
            msg_send![navigation, initWithRootViewController: &*controller];
        let _: () = msg_send![&*presenter, presentViewController: &*navigation, animated: Bool::YES,
            completion: None::<&Block<dyn Fn()>>];
    }
    Ok(())
}
