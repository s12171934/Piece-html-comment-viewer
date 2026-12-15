//! 화면 배치(사이드바 너비·접힘, 댓글 목록과 DOM 트리의 비율). 작업 기록(`workspace.json`)에
//! 작업 폴더와 함께 두고 다음 활성화에 복원한다. 설정 범위에는 두지 않는다(설정이 아니라 작업 상태).

use serde::{Deserialize, Serialize};

/// 사이드바 너비·접힘과 우측 사이드바 안의 위아래 비율.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PaneLayout {
    /// 좌측(파일) 사이드바 너비(pt).
    pub left_width: f64,
    /// 우측(댓글) 사이드바 너비(pt).
    pub right_width: f64,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    /// DOM 트리를 켰을 때 댓글 목록이 차지하는 높이 비율.
    pub list_fraction: f64,
}

impl PaneLayout {
    pub const LEFT_DEFAULT: f64 = 260.0;
    pub const LEFT_MIN: f64 = 180.0;
    pub const LEFT_MAX: f64 = 480.0;
    pub const RIGHT_DEFAULT: f64 = 340.0;
    pub const RIGHT_MIN: f64 = 280.0;
    pub const RIGHT_MAX: f64 = 600.0;
    pub const LIST_DEFAULT: f64 = 0.55;
    pub const LIST_MIN: f64 = 0.15;
    pub const LIST_MAX: f64 = 0.85;
    /// 두 사이드바 사이에 남겨 둘 웹뷰의 최소 너비(pt). 어댑터가 제약으로 건다.
    pub const WEB_MIN: f64 = 360.0;

    /// 범위를 벗어나거나 숫자가 아닌 값을 기본값 쪽으로 고친다.
    pub fn clamped(self) -> Self {
        fn fit(v: f64, min: f64, max: f64, default: f64) -> f64 {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                default
            }
        }
        Self {
            left_width: fit(
                self.left_width,
                Self::LEFT_MIN,
                Self::LEFT_MAX,
                Self::LEFT_DEFAULT,
            ),
            right_width: fit(
                self.right_width,
                Self::RIGHT_MIN,
                Self::RIGHT_MAX,
                Self::RIGHT_DEFAULT,
            ),
            list_fraction: fit(
                self.list_fraction,
                Self::LIST_MIN,
                Self::LIST_MAX,
                Self::LIST_DEFAULT,
            ),
            ..self
        }
    }
}

impl Default for PaneLayout {
    fn default() -> Self {
        Self {
            left_width: Self::LEFT_DEFAULT,
            right_width: Self::RIGHT_DEFAULT,
            left_collapsed: false,
            right_collapsed: false,
            list_fraction: Self::LIST_DEFAULT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_out_of_range_and_fills_missing_fields() {
        let l: PaneLayout =
            serde_json::from_str(r#"{"leftWidth": 9000, "rightWidth": -3, "leftCollapsed": true}"#)
                .unwrap();
        let l = l.clamped();
        assert_eq!(l.left_width, PaneLayout::LEFT_MAX);
        assert_eq!(l.right_width, PaneLayout::RIGHT_MIN);
        assert!(l.left_collapsed);
        assert!(!l.right_collapsed);
        assert_eq!(l.list_fraction, PaneLayout::LIST_DEFAULT);
        let nan = PaneLayout {
            list_fraction: f64::NAN,
            ..PaneLayout::default()
        };
        assert_eq!(nan.clamped().list_fraction, PaneLayout::LIST_DEFAULT);
    }
}
