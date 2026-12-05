//! Shared response shapes (design 8.1): lists are `{"data": [...], "meta": {...}}`.

use loco_rs::{controller::views::pagination::PagerMeta, model::query::PageResponse};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// RFC 3339 in UTC with a `Z` suffix and whole seconds (design 8.1).
#[must_use]
pub fn rfc3339(t: chrono::DateTime<chrono::FixedOffset>) -> String {
    t.to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PageMeta {
    #[ts(type = "number")]
    pub page: u64,
    #[ts(type = "number")]
    pub page_size: u64,
    #[ts(type = "number")]
    pub total_pages: u64,
    #[ts(type = "number")]
    pub total_items: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CursorPageMeta {
    #[ts(type = "number")]
    pub page_size: u64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum ListMeta {
    Page(PageMeta),
    Cursor(CursorPageMeta),
}

impl From<PagerMeta> for ListMeta {
    fn from(meta: PagerMeta) -> Self {
        Self::Page(PageMeta {
            page: meta.page,
            page_size: meta.page_size,
            total_pages: meta.total_pages,
            total_items: meta.total_items,
        })
    }
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct ListResponse<T> {
    pub data: Vec<T>,
    #[ts(as = "PageMeta")]
    pub meta: PagerMeta,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct CursorListResponse<T> {
    pub data: Vec<T>,
    pub meta: ListMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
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
