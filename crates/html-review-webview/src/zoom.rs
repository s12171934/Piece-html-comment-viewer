//! 웹뷰 확대·축소 단축키의 단계 계산(AppKit 없음).
//!
//! Safari 와 같게 나눈다. 트랙패드 핀치(두 손가락 두 번 탭 포함)는 화면을 그대로 키우는 배율
//! (`magnification`)이고, ⌘+ · ⌘- · ⌘0 은 페이지를 다시 배치하는 확대(`pageZoom`)를 아래 단계로 바꾼다.
//! ⌘0 은 둘 다 실제 크기로 되돌린다.

/// ⌘+ · ⌘- 가 오가는 페이지 확대 단계. Safari 단계에 큰 문서를 한눈에 보기 위한 25·33% 를 더했다.
pub const PAGE_ZOOM_STEPS: [f64; 13] = [
    0.25, 0.33, 0.5, 0.75, 0.85, 1.0, 1.15, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];

/// 단축키 하나가 하는 일.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomKey {
    In,
    Out,
    Reset,
}

impl ZoomKey {
    /// ⌘ 와 함께 눌린 글자(`charactersIgnoringModifiers`). `=` 은 ⇧ 없이 누른 `+` 자리다.
    pub fn from_key(chars: &str) -> Option<Self> {
        match chars {
            "=" | "+" => Some(Self::In),
            "-" | "_" => Some(Self::Out),
            "0" => Some(Self::Reset),
            _ => None,
        }
    }
}

/// 지금 페이지 확대에서 다음 단계. 끝 단계에서는 `None`(바꿀 것 없음).
pub fn next_page_zoom(current: f64, key: ZoomKey) -> Option<f64> {
    const EPS: f64 = 0.001;
    match key {
        ZoomKey::In => PAGE_ZOOM_STEPS.iter().copied().find(|s| *s > current + EPS),
        ZoomKey::Out => PAGE_ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|s| *s < current - EPS),
        ZoomKey::Reset => Some(1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(ZoomKey::from_key("="), Some(ZoomKey::In));
        assert_eq!(ZoomKey::from_key("+"), Some(ZoomKey::In));
        assert_eq!(ZoomKey::from_key("-"), Some(ZoomKey::Out));
        assert_eq!(ZoomKey::from_key("0"), Some(ZoomKey::Reset));
        assert_eq!(ZoomKey::from_key("9"), None);
    }

    #[test]
    fn steps_move_one_at_a_time_and_stop_at_the_ends() {
        assert_eq!(next_page_zoom(1.0, ZoomKey::In), Some(1.15));
        assert_eq!(next_page_zoom(1.0, ZoomKey::Out), Some(0.85));
        assert_eq!(next_page_zoom(3.0, ZoomKey::In), None);
        assert_eq!(next_page_zoom(0.5, ZoomKey::Out), Some(0.33));
        assert_eq!(next_page_zoom(0.25, ZoomKey::Out), None);
        assert_eq!(next_page_zoom(2.0, ZoomKey::Reset), Some(1.0));
        // 단계 사이 값(다른 곳에서 바뀐 확대)은 가까운 다음 단계로 간다.
        assert_eq!(next_page_zoom(1.1, ZoomKey::In), Some(1.15));
        assert_eq!(next_page_zoom(1.1, ZoomKey::Out), Some(1.0));
    }
}
