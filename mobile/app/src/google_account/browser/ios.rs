use super::{BrowserReturn, RETURN, receive_url};
use block2::RcBlock;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, extern_protocol, msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyObject, Bool, NSObject},
};
use objc2_foundation::{NSString, NSURL};
use std::{cell::RefCell, io};
use url::Url;

#[link(name = "AuthenticationServices", kind = "framework")]
unsafe extern "C" {}

extern_protocol!(
    unsafe trait ASWebAuthenticationPresentationContextProviding {
        #[unsafe(method(presentationAnchorForWebAuthenticationSession:))]
        fn anchor(&self, session: &AnyObject) -> Retained<AnyObject>;
    }
);

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<AnyObject>]
    struct SoraGooglePresentation;

    unsafe impl ASWebAuthenticationPresentationContextProviding for SoraGooglePresentation {
        #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
        fn anchor(&self, _session: &AnyObject) -> Retained<AnyObject> {
            self.ivars().clone()
        }
    }
);

thread_local! {
    static PRESENTATION: RefCell<Option<Retained<SoraGooglePresentation>>> = const { RefCell::new(None) };
}

pub(super) fn open(url: &Url) -> io::Result<()> {
    let main = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("Cần mở đăng nhập trên luồng chính"))?;
    let address = NSURL::URLWithString(&NSString::from_str(url.as_str()))
        .ok_or_else(|| io::Error::other("Địa chỉ đăng nhập không hợp lệ"))?;
    let scheme = NSString::from_str("app.soravibe.mobile");
    let completion = RcBlock::new(|callback: *mut AnyObject, _error: *mut AnyObject| {
        PRESENTATION.with_borrow_mut(|presentation| *presentation = None);
        if let Some(callback) = unsafe { callback.as_ref() } {
            let address: Retained<NSString> = unsafe { msg_send![callback, absoluteString] };
            receive_url(&address.to_string());
        } else if let Ok(mut result) = RETURN.lock() {
            *result = Some(BrowserReturn::Cancelled);
        }
    });
    // UIKit provides the presentation window on the same thread as Sora's Settings.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        let window: Option<Retained<AnyObject>> = msg_send![&*app, keyWindow];
        let window = window.ok_or_else(|| io::Error::other("Không tìm thấy cửa sổ Sora"))?;
        let provider: Retained<SoraGooglePresentation> = msg_send![
            super(SoraGooglePresentation::alloc(main).set_ivars(window)),
            init
        ];
        let session: Allocated<AnyObject> = msg_send![class!(ASWebAuthenticationSession), alloc];
        let session: Retained<AnyObject> = msg_send![session, initWithURL: &*address,
            callbackURLScheme: &*scheme, completionHandler: &*completion];
        let _: () = msg_send![&*session, setPresentationContextProvider: &*provider];
        PRESENTATION.with_borrow_mut(|presentation| *presentation = Some(provider));
        let started: Bool = msg_send![&*session, start];
        if !started.as_bool() {
            PRESENTATION.with_borrow_mut(|presentation| *presentation = None);
            return Err(io::Error::other("Không mở được đăng nhập Google"));
        }
    }
    Ok(())
}
