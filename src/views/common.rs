//! Shared response shapes (design 8.1): lists are `{"data": [...], "meta": {...}}`.

use loco_rs::{controller::views::pagination::PagerMeta, model::query::PageResponse};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct ListResponse<T> {
    pub data: Vec<T>,
    pub meta: PagerMeta,
}

impl<T> ListResponse<T> {
    /// Map every row of a loco page through `f`, keeping the page metadata.
    pub fn from_page<M>(page: PageResponse<M>, f: impl FnMut(M) -> T) -> Self {
        Self {
            data: page.page.into_iter().map(f).collect(),
            meta: page.meta,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_data_and_meta() {
        let page = PageResponse {
            page: vec![1, 2],
            meta: PagerMeta {
                page: 1,
                page_size: 25,
                total_pages: 1,
                total_items: 2,
            },
        };
        let body = serde_json::to_value(ListResponse::from_page(page, |n| n * 10)).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "data": [10, 20],
                "meta": {"page": 1, "page_size": 25, "total_pages": 1, "total_items": 2}
            })
        );
    }
}
