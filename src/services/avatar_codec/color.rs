use image::{DynamicImage, RgbImage, RgbaImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

pub(super) fn convert_to_srgb_8bit(img: DynamicImage, icc_profile: Option<&[u8]>) -> DynamicImage {
    let has_alpha = img.color().has_alpha();
    if let Some(icc_bytes) = icc_profile {
        if let Ok(src_profile) = ColorProfile::new_from_slice(icc_bytes) {
            let dst_profile = ColorProfile::new_srgb();
            let opts = TransformOptions::default();

            match (&img, src_profile.color_space) {
                (DynamicImage::ImageRgb8(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::Rgb,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u8; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgb8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageRgba8(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::Rgba,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u8; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbaImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgba8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageLuma8(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::Gray,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u8; buf.as_raw().len() * 3];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgb8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageLumaA8(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_8bit(
                        Layout::GrayAlpha,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u8; (buf.width() * buf.height() * 4) as usize];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                RgbaImage::from_raw(buf.width(), buf.height(), out)
                            {
                                return DynamicImage::ImageRgba8(out_img);
                            }
                        }
                    }
                }
                (DynamicImage::ImageRgb16(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::Rgb,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u16; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgb8(
                                    DynamicImage::ImageRgb16(out_img).to_rgb8(),
                                );
                            }
                        }
                    }
                }
                (DynamicImage::ImageRgba16(buf), DataColorSpace::Rgb) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::Rgba,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u16; buf.as_raw().len()];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgba8(
                                    DynamicImage::ImageRgba16(out_img).to_rgba8(),
                                );
                            }
                        }
                    }
                }
                (DynamicImage::ImageLuma16(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::Gray,
                        &dst_profile,
                        Layout::Rgb,
                        opts,
                    ) {
                        let mut out = vec![0_u16; (buf.width() * buf.height() * 3) as usize];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgb<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgb8(
                                    DynamicImage::ImageRgb16(out_img).to_rgb8(),
                                );
                            }
                        }
                    }
                }
                (DynamicImage::ImageLumaA16(buf), DataColorSpace::Gray) => {
                    if let Ok(tr) = src_profile.create_transform_16bit(
                        Layout::GrayAlpha,
                        &dst_profile,
                        Layout::Rgba,
                        opts,
                    ) {
                        let mut out = vec![0_u16; (buf.width() * buf.height() * 4) as usize];
                        if tr.transform(buf.as_raw(), &mut out).is_ok() {
                            if let Some(out_img) =
                                image::ImageBuffer::<image::Rgba<u16>, Vec<u16>>::from_raw(
                                    buf.width(),
                                    buf.height(),
                                    out,
                                )
                            {
                                return DynamicImage::ImageRgba8(
                                    DynamicImage::ImageRgba16(out_img).to_rgba8(),
                                );
                            }
                        }
                    }
                }
                (_, DataColorSpace::Rgb) => {
                    if has_alpha {
                        let buf = img.to_rgba8();
                        if let Ok(tr) = src_profile.create_transform_8bit(
                            Layout::Rgba,
                            &dst_profile,
                            Layout::Rgba,
                            opts,
                        ) {
                            let mut out = vec![0_u8; buf.as_raw().len()];
                            if tr.transform(buf.as_raw(), &mut out).is_ok() {
                                if let Some(out_img) =
                                    RgbaImage::from_raw(buf.width(), buf.height(), out)
                                {
                                    return DynamicImage::ImageRgba8(out_img);
                                }
                            }
                        }
                    } else {
                        let buf = img.to_rgb8();
                        if let Ok(tr) = src_profile.create_transform_8bit(
                            Layout::Rgb,
                            &dst_profile,
                            Layout::Rgb,
                            opts,
                        ) {
                            let mut out = vec![0_u8; buf.as_raw().len()];
                            if tr.transform(buf.as_raw(), &mut out).is_ok() {
                                if let Some(out_img) =
                                    RgbImage::from_raw(buf.width(), buf.height(), out)
                                {
                                    return DynamicImage::ImageRgb8(out_img);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if has_alpha {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    }
}
