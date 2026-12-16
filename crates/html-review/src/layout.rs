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
    /// 표면 전체의 최소 높이(pt). 호스트(보드)가 재는 최소 크기의 높이다(계약 상한 592 이하).
    pub const SURFACE_MIN_HEIGHT: f64 = 400.0;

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

/// 주어진 폭에 맞춘 사이드바 너비. `None` 은 숨김(사용자가 접었거나 공간이 모자라 잠시 접음).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneFit {
    pub left: Option<f64>,
    pub right: Option<f64>,
}

impl PaneLayout {
    /// 폭 `total`(분할선 두께 `divider` 포함)에 맞춘 실제 너비. 기록된 너비(사용자가 정한 값)는 바꾸지
    /// 않는다.
    ///
    /// 1. 남는 폭이 충분하면 기록된 너비 그대로다(창 크기 변경은 웹뷰만 늘고 준다).
    /// 2. 모자라면 웹뷰를 [`Self::WEB_MIN`] 으로 지키며 사이드바를 최소 너비까지 비례로 줄인다.
    /// 3. 그래도 모자라면 파일 사이드바, 다음 댓글 사이드바를 잠시 접는다. `keep_left`·`keep_right` 는
    ///    사용자가 이 폭에서 직접 편 쪽이라 접지 않는다(그때는 웹뷰가 최소보다 좁아진다).
    pub fn fit(&self, total: f64, divider: f64, keep_left: bool, keep_right: bool) -> PaneFit {
        let mut show_left = !self.left_collapsed;
        let mut show_right = !self.right_collapsed;
        let need = |l: bool, r: bool| {
            Self::WEB_MIN
                + if l { Self::LEFT_MIN + divider } else { 0.0 }
                + if r { Self::RIGHT_MIN + divider } else { 0.0 }
        };
        if show_left && !keep_left && total < need(show_left, show_right) {
            show_left = false;
        }
        if show_right && !keep_right && total < need(show_left, show_right) {
            show_right = false;
        }
        let mut left = if show_left { self.left_width } else { 0.0 };
        let mut right = if show_right { self.right_width } else { 0.0 };
        let dividers = f64::from(u8::from(show_left) + u8::from(show_right)) * divider;
        let room = total - Self::WEB_MIN - dividers;
        let over = left + right - room;
        if over > 0.0 {
            let slack_left = if show_left {
                left - Self::LEFT_MIN
            } else {
                0.0
            };
            let slack_right = if show_right {
                right - Self::RIGHT_MIN
            } else {
                0.0
            };
            let slack = slack_left + slack_right;
            if slack > 0.0 {
                let cut = over.min(slack);
                left -= cut * slack_left / slack;
                right -= cut * slack_right / slack;
            }
        }
        PaneFit {
            left: show_left.then_some(left.round()),
            right: show_right.then_some(right.round()),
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

    const D: f64 = 1.0;

    #[test]
    fn wide_enough_keeps_recorded_widths() {
        let l = PaneLayout::default();
        let fit = l.fit(1440.0, D, false, false);
        assert_eq!(fit.left, Some(PaneLayout::LEFT_DEFAULT));
        assert_eq!(fit.right, Some(PaneLayout::RIGHT_DEFAULT));
        // 웹뷰가 딱 최소가 되는 폭까지 그대로다.
        let exact = 260.0 + 340.0 + PaneLayout::WEB_MIN + 2.0 * D;
        assert_eq!(l.fit(exact, D, false, false).left, Some(260.0));
    }

    #[test]
    fn narrow_shrinks_sidebars_in_proportion_to_their_slack() {
        let l = PaneLayout::default(); // 여유: 왼쪽 80, 오른쪽 60
        let total = 260.0 + 340.0 + PaneLayout::WEB_MIN + 2.0 * D - 70.0;
        let fit = l.fit(total, D, false, false);
        assert_eq!(fit.left, Some(220.0));
        assert_eq!(fit.right, Some(310.0));
    }

    #[test]
    fn too_narrow_collapses_files_first_then_comments() {
        let l = PaneLayout::default();
        // 보드 기본 창(피스 약 764 pt): 세 칸 최소(822)가 안 되므로 파일만 접는다.
        let fit = l.fit(764.0, D, false, false);
        assert_eq!(fit.left, None);
        assert_eq!(fit.right, Some(340.0));
        let fit = l.fit(700.0, D, false, false);
        assert_eq!((fit.left, fit.right), (None, Some(339.0)));
        let fit = l.fit(600.0, D, false, false);
        assert_eq!((fit.left, fit.right), (None, None));
    }

    #[test]
    fn a_side_the_user_opened_stays_open() {
        let l = PaneLayout::default();
        // 파일을 직접 펴면 파일은 남고, 모자라는 폭은 댓글을 접어 만든다.
        let fit = l.fit(764.0, D, true, false);
        assert_eq!((fit.left, fit.right), (Some(260.0), None));
        // 둘 다 직접 폈으면 둘 다 최소 너비로 두고 웹뷰가 좁아진다.
        let fit = l.fit(764.0, D, true, true);
        assert_eq!(
            (fit.left, fit.right),
            (Some(PaneLayout::LEFT_MIN), Some(PaneLayout::RIGHT_MIN))
        );
        let fit = l.fit(600.0, D, false, true);
        assert_eq!((fit.left, fit.right), (None, Some(PaneLayout::RIGHT_MIN)));
    }

    #[test]
    fn user_collapsed_sides_stay_hidden_and_give_room() {
        let l = PaneLayout {
            left_collapsed: true,
            ..PaneLayout::default()
        };
        let fit = l.fit(764.0, D, false, false);
        assert_eq!((fit.left, fit.right), (None, Some(340.0)));
    }
}
