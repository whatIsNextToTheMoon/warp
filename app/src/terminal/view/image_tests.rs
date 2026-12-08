use std::sync::Arc;

use warp_terminal::ImageProtocol;
use warp_terminal::model::image_map::StoredImageMetadata;
use warp_terminal::model::kitty::KittyImageMetadata;
use warpui::App;
use warpui::assets::asset_cache::AssetState;
use warpui::geometry::vector::Vector2I;
use warpui::image_cache::{
    AnimatedImageBehavior, CacheOption, FitType, Image, ImageCache, StaticImage,
};

use super::*;
use crate::test_util::terminal::{add_window_with_terminal, initialize_app_for_terminal_view};

fn receive_image(app: &mut App, terminal: &ViewHandle<TerminalView>, bytes: &[u8]) {
    terminal.update(app, |view, ctx| {
        view.handle_terminal_event(
            &ModelEvent::ImageReceived {
                image_id: 42,
                image_data: bytes.to_vec(),
                image_protocol: ImageProtocol::Kitty,
            },
            ctx,
        );
    });
}

fn rendered_image(app: &App, terminal: &ViewHandle<TerminalView>) -> Arc<StaticImage> {
    terminal.read(app, |view, ctx| {
        let source = view.model.lock().image_cache_namespace.asset_source(42);
        let AssetState::Loaded { data } = ImageCache::as_ref(ctx).image(
            source,
            Vector2I::new(2, 2),
            FitType::Stretch,
            AnimatedImageBehavior::FullAnimation,
            CacheOption::BySize,
            None,
            AssetCache::as_ref(ctx),
        ) else {
            panic!("Expected the terminal image to be cached");
        };
        let Image::Static(image) = data.as_ref() else {
            panic!("Expected a static frame");
        };
        image.clone()
    })
}

#[test]
fn terminal_image_same_id_keeps_each_terminals_pixels_when_frames_update() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);
        let first = add_window_with_terminal(&mut app, None);
        let second = add_window_with_terminal(&mut app, None);

        receive_image(&mut app, &first, b"warp-img:rgba:1:1:\xff\x00\x00\xff");
        let first_frame = rendered_image(&app, &first);
        receive_image(&mut app, &second, b"warp-img:rgba:1:1:\x00\x00\xff\xff");
        let second_frame = rendered_image(&app, &second);

        assert_eq!(
            &rendered_image(&app, &first).rgba_bytes()[..4],
            &[255, 0, 0, 255]
        );
        assert_eq!(&second_frame.rgba_bytes()[..4], &[0, 0, 255, 255]);
        assert!(Arc::ptr_eq(&first_frame, &rendered_image(&app, &first)));

        receive_image(&mut app, &first, b"warp-img:rgba:1:1:\x00\xff\x00\xff");

        assert_eq!(
            &rendered_image(&app, &first).rgba_bytes()[..4],
            &[0, 255, 0, 255]
        );
        assert_eq!(
            &rendered_image(&app, &second).rgba_bytes()[..4],
            &[0, 0, 255, 255]
        );
        assert!(Arc::ptr_eq(&second_frame, &rendered_image(&app, &second)));
    });
}

#[test]
fn terminal_image_eviction_only_removes_the_owning_terminals_metadata() {
    App::test((), |mut app| async move {
        initialize_app_for_terminal_view(&mut app);
        let first = add_window_with_terminal(&mut app, None);
        let second = add_window_with_terminal(&mut app, None);
        let evicted_asset = first.update(&mut app, |view, _| {
            let mut model = view.model.lock();
            model.image_id_to_metadata.insert(
                42,
                StoredImageMetadata::Kitty(KittyImageMetadata::default()),
            );
            model.image_cache_namespace.asset_id(42)
        });
        second.update(&mut app, |view, _| {
            view.model.lock().image_id_to_metadata.insert(
                42,
                StoredImageMetadata::Kitty(KittyImageMetadata::default()),
            );
        });

        AssetCache::handle(&app).update(&mut app, |_, ctx| {
            ctx.emit(AssetCacheEvent::RawAssetsEvicted {
                asset_ids: vec![evicted_asset],
            });
        });

        first.read(&app, |view, _| {
            assert!(!view.model.lock().image_id_to_metadata.contains_key(&42))
        });
        second.read(&app, |view, _| {
            assert!(view.model.lock().image_id_to_metadata.contains_key(&42))
        });
    });
}
