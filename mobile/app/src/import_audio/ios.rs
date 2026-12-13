use super::{SelectedAudio, Selection, finish, publish};
use objc2::{
    MainThreadMarker, MainThreadOnly, class, define_class, extern_protocol, msg_send,
    rc::{Allocated, Retained, autoreleasepool},
    runtime::{AnyObject, Bool, NSObject},
};
use objc2_core_media::CMTime;
use objc2_foundation::{NSArray, NSString, NSURL};
use std::{cell::RefCell, fs::File, io, path::Path};

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

extern_protocol!(
    unsafe trait UIDocumentPickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, picker: &AnyObject, urls: &NSArray<NSURL>);

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, picker: &AnyObject);
    }
);

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct SoraAudioPickerDelegate;

    unsafe impl UIDocumentPickerDelegate for SoraAudioPickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &AnyObject, urls: &NSArray<NSURL>) {
            // The picker was opened in copy mode. The copies are readable in Sora's sandbox.
            let paths = (0..urls.count())
                .map(|index| {
                    urls.objectAtIndex(index)
                        .path()
                        .map(|path| path.to_string())
                })
                .collect::<Vec<_>>();
            std::thread::spawn(move || {
                for path in paths {
                    let audio = autoreleasepool(|_| path.as_deref().and_then(inspect));
                    publish(audio.map_or(Selection::Unreadable, Selection::File));
                }
                finish();
            });
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &AnyObject) {
            finish();
        }
    }
);

thread_local! {
    // UIKit uses a weak delegate reference and calls it on the main thread.
    static DELEGATE: RefCell<Option<Retained<SoraAudioPickerDelegate>>> = const { RefCell::new(None) };
}

pub(super) fn open() -> io::Result<()> {
    let main =
        MainThreadMarker::new().ok_or_else(|| io::Error::other("Luồng giao diện chưa sẵn sàng"))?;
    // UIKit requires a presented view controller and delegate to be set from the main thread.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        let window: Option<Retained<AnyObject>> = msg_send![&*app, keyWindow];
        let window = window
            .or_else(|| {
                let windows: Retained<NSArray<AnyObject>> = msg_send![&*app, windows];
                windows.lastObject()
            })
            .ok_or_else(|| io::Error::other("Không tìm thấy cửa sổ Sora"))?;
        let presenter: Option<Retained<AnyObject>> = msg_send![&*window, rootViewController];
        let mut presenter =
            presenter.ok_or_else(|| io::Error::other("Cửa sổ Sora chưa sẵn sàng"))?;
        while let Some(presented) = msg_send![&*presenter, presentedViewController] {
            presenter = presented;
        }
        let audio: Option<Retained<AnyObject>> =
            msg_send![class!(UTType), typeWithIdentifier: &*NSString::from_str("public.audio")];
        let audio = audio.ok_or_else(|| io::Error::other("Không tìm thấy bộ chọn tệp nhạc"))?;
        let types = NSArray::from_slice(&[&*audio]);
        let picker: Allocated<AnyObject> = msg_send![class!(UIDocumentPickerViewController), alloc];
        let picker: Retained<AnyObject> =
            msg_send![picker, initForOpeningContentTypes: &*types, asCopy: Bool::YES];
        let delegate: Retained<SoraAudioPickerDelegate> =
            msg_send![SoraAudioPickerDelegate::alloc(main), init];
        let _: () = msg_send![&*picker, setDelegate: &*delegate];
        let _: () = msg_send![&*picker, setAllowsMultipleSelection: Bool::YES];
        DELEGATE.with_borrow_mut(|holder| *holder = Some(delegate));
        let no_completion: Option<&block2::Block<dyn Fn()>> = None;
        let _: () = msg_send![&*presenter, presentViewController: &*picker, animated: Bool::YES, completion: no_completion];
    }
    Ok(())
}

fn inspect(path: &str) -> Option<SelectedAudio> {
    let file = File::open(path).ok()?;
    let size = file.metadata().ok().map(|metadata| metadata.len());
    let name = Path::new(path).file_name()?.to_str()?.to_owned();
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    // These are file URLs in the app's sandbox, so synchronous metadata reads run on this worker.
    unsafe {
        let options: Option<&AnyObject> = None;
        let asset: Retained<AnyObject> =
            msg_send![class!(AVURLAsset), URLAssetWithURL: &*url, options: options];
        let audio: Retained<NSArray<AnyObject>> =
            msg_send![&*asset, tracksWithMediaType: &*NSString::from_str("soun")];
        if audio.count() == 0 {
            return None;
        }
        let metadata: Retained<NSArray<AnyObject>> = msg_send![&*asset, commonMetadata];
        let mut title = String::new();
        let mut artist = String::new();
        let mut album = String::new();
        for index in 0..metadata.count() {
            let item = metadata.objectAtIndex(index);
            let key: Option<Retained<NSString>> = msg_send![&*item, commonKey];
            let value: Option<Retained<NSString>> = msg_send![&*item, stringValue];
            if let (Some(key), Some(value)) = (key, value) {
                match key.to_string().as_str() {
                    "title" => title = value.to_string(),
                    "artist" => artist = value.to_string(),
                    "albumName" => album = value.to_string(),
                    _ => {}
                }
            }
        }
        let duration: CMTime = msg_send![&*asset, duration];
        Some(SelectedAudio {
            file,
            name,
            mime: String::new(),
            title,
            artist,
            album,
            size,
            duration: duration.seconds() as u32,
        })
    }
}
