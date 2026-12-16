use crate::annotations::AnnotationCanvas;
use bytes::Bytes;
use freya::{
	elements::image::ImageHandle,
	engine::prelude::{AlphaType, SkData, SkImage},
	prelude::*,
};
use mr_imp::{MRSFile, PageImage};
use std::{cell::RefCell, ops::Deref, rc::Rc, sync::Arc};

#[derive(Clone)]
pub struct OpenPiece(pub Arc<MRSFile>);

impl Deref for OpenPiece {
	type Target = MRSFile;

	fn deref(&self) -> &Self::Target {
		&*self.0
	}
}

fn page_image_handle(image: &PageImage) -> Option<ImageHandle> {
	match image {
		PageImage::Png(bytes) => {
			let data = unsafe { SkData::new_bytes(bytes.as_slice()) };
			let sk_image = SkImage::from_encoded(data)?;
			Some(ImageHandle::new(sk_image, Bytes::from(bytes.clone())))
		}
		PageImage::DynImg(img) => {
			let rgba = img.to_rgba8();
			let (width, height) = (rgba.width(), rgba.height());
			let bytes = Bytes::from(rgba.into_raw());
			ImageHandle::from_rgba(width, height, bytes, AlphaType::Unpremul)
		}
	}
}

pub fn piece_view(piece: OpenPiece) -> impl IntoElement {
	let image_datas = use_hook(|| Rc::new(RefCell::new(Vec::<Option<ImageHandle>>::new())));
	{
		let mut datas = image_datas.borrow_mut();
		if datas.len() != piece.pages.len() {
			datas.resize(piece.pages.len(), None);
		}
		for (i, images) in piece.pages.iter().enumerate() {
			if datas[i].is_none() {
				datas[i] = images.page.as_ref().ok().and_then(page_image_handle);
			}
		}
	}

	let pages = {
		let datas = image_datas.borrow();
		datas
			.iter()
			.enumerate()
			.filter_map(|(_index, data)| {
				let image = data.clone()?;
				Some(Page { image }.into_element())
			})
			.collect::<Vec<_>>()
	};

	rect().expanded().background((20, 20, 20)).child(
		ScrollView::new()
			.width(Size::fill())
			.height(Size::fill())
			.child(rect().width(Size::fill()).vertical().children(pages)),
	)
}

#[derive(PartialEq, Clone)]
struct Page {
	image: ImageHandle,
}

impl Component for Page {
	fn render(&self) -> impl IntoElement {
		rect()
			.width(Size::fill())
			.vertical()
			.child(
				AnnotationCanvas {
					children: ElementChildren::Owned(vec![image(self.image.clone())
						.width(Size::fill())
						.height(Size::px(283.))
						.aspect_ratio(AspectRatio::Min)
						.into_element()]),
					fill: false,
				}
				.into_element(),
			)
			.child(rect().width(Size::fill()).height(Size::px(3.)))
	}
}
