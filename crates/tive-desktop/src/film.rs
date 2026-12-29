//! Films and sounds that play among other things, drawn by us and not by a view of the system: so
//! they scroll, are cut off and lie below menus as all else does. On a Mac only; elsewhere the
//! program of the system plays them.

#[cfg(mac)]
pub use mac::Film;
#[cfg(not(mac))]
pub use none::Film;

#[cfg(mac)]
mod mac {
    use std::cell::RefCell;
    use std::ptr::null_mut;

    use gpui::{AnyElement, IntoElement as _, SurfaceSource, prelude::*, surface};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread as _, MainThreadMarker};
    use objc2_av_foundation::{AVPlayer, AVPlayerItemVideoOutput};
    use objc2_core_foundation::CFRetained;
    use objc2_core_media::CMTime;
    use objc2_core_video::{
        CVPixelBuffer, kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey,
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    };
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
    use objc2_quartz_core::CACurrentMediaTime;

    pub struct Film {
        player: Retained<AVPlayer>,
        pictures: Retained<AVPlayerItemVideoOutput>,
        /// The one that is shown until there is a newer one.
        last: RefCell<Option<CFRetained<CVPixelBuffer>>>,
    }

    impl Film {
        pub fn new(address: &str) -> Option<Self> {
            let main = MainThreadMarker::new()?;
            let address = NSURL::URLWithString(&NSString::from_str(address))?;
            // The one kind of picture that gpui paints.
            let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
            let metal = NSNumber::new_bool(true);
            // SAFETY: The names are constants of the system, which NSString can stand for, and all
            // that belongs to a player is used on the main thread.
            unsafe {
                let name = |name: &objc2_core_foundation::CFString| &*std::ptr::from_ref(name).cast::<NSString>();
                let wanted: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(
                    &[name(kCVPixelBufferPixelFormatTypeKey), name(kCVPixelBufferMetalCompatibilityKey)],
                    &[format.as_ref(), metal.as_ref()],
                );
                let pictures = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                    AVPlayerItemVideoOutput::alloc(),
                    Some(&wanted),
                );
                let player = AVPlayer::playerWithURL(&address, main);
                player.currentItem()?.addOutput(&pictures);
                Some(Self { player, pictures, last: RefCell::default() })
            }
        }

        pub fn play(&self) {
            // SAFETY: On the main thread, as `new` made sure. So are all calls below.
            unsafe { self.player.play() }
        }

        pub fn pause(&self) {
            // SAFETY: As above.
            unsafe { self.player.pause() }
        }

        /// Where it is, and how long it is once that is known, in seconds.
        pub fn times(&self) -> (f64, Option<f64>) {
            // SAFETY: As above.
            unsafe {
                let long = self.player.currentItem().map(|item| item.duration().seconds());
                (self.player.currentTime().seconds().max(0.), long.filter(|long| long.is_finite() && *long > 0.))
            }
        }

        pub fn go(&self, seconds: f64) {
            // SAFETY: As above. A moment beside it would be quicker, but a slider that jumps is worse.
            unsafe {
                let none = CMTime::new(0, 1);
                self.player.seekToTime_toleranceBefore_toleranceAfter(CMTime::with_seconds(seconds, 600), none, none);
            }
        }

        /// Why it cannot be played.
        pub fn problem(&self) -> Option<String> {
            // SAFETY: As above.
            let error = unsafe { self.player.currentItem()?.error()? };
            Some(error.localizedDescription().to_string())
        }

        /// How wide it is for its height, once there is a picture.
        pub fn shape(&self) -> Option<f32> {
            use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
            self.newest();
            let last = self.last.borrow();
            let last = last.as_ref()?;
            Some(CVPixelBufferGetWidth(last) as f32 / CVPixelBufferGetHeight(last).max(1) as f32)
        }

        fn newest(&self) {
            // SAFETY: As above; it may leave out when the picture is for.
            let new = unsafe {
                let now = self.pictures.itemTimeForHostTime(CACurrentMediaTime());
                let is_new = self.pictures.hasNewPixelBufferForItemTime(now);
                is_new.then(|| self.pictures.copyPixelBufferForItemTime_itemTimeForDisplay(now, null_mut())).flatten()
            };
            if let Some(new) = new {
                *self.last.borrow_mut() = Some(new.into());
            }
        }

        pub fn picture(&self) -> Option<AnyElement> {
            self.newest();
            let last = self.last.borrow().clone()?;
            Some(surface(SurfaceSource::from(last)).size_full().into_any_element())
        }
    }

    impl Drop for Film {
        fn drop(&mut self) {
            self.pause();
        }
    }
}

#[cfg(not(mac))]
mod none {
    use gpui::AnyElement;

    /// There is none.
    pub enum Film {}

    impl Film {
        pub fn new(_: &str) -> Option<Self> {
            None
        }

        pub fn play(&self) {
            match *self {}
        }

        pub fn pause(&self) {
            match *self {}
        }

        pub fn times(&self) -> (f64, Option<f64>) {
            match *self {}
        }

        pub fn go(&self, _: f64) {
            match *self {}
        }

        pub fn problem(&self) -> Option<String> {
            match *self {}
        }

        pub fn shape(&self) -> Option<f32> {
            match *self {}
        }

        pub fn picture(&self) -> Option<AnyElement> {
            match *self {}
        }
    }
}
