//! 副窗口横向并排与磁吸对齐的纯几何规则（REQ-0014）。
//!
//! 坐标一律是**逻辑像素**（与 gpui `Bounds` / 显示器 `visible_bounds` 同一口径），
//! 不依赖 gpui 或 Win32，方便在 CI 直接做单元测试。

/// 逻辑像素矩形：左上角 `(x, y)` + 宽高 `(w, h)`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// 两矩形的重叠面积（无重叠为 0）。用于挑主窗所在显示器的可见工作区。
    pub fn overlap_area(self, other: Rect) -> f32 {
        let ox = (self.right().min(other.right()) - self.x.max(other.x)).max(0.0);
        let oy = (self.bottom().min(other.bottom()) - self.y.max(other.y)).max(0.0);
        ox * oy
    }
}

/// 副窗贴在主窗左侧还是右侧。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockSide {
    Left,
    Right,
}

/// 松手停稳后触发磁吸的最大偏差（横向 36px、纵向 64px）。
pub const SNAP_X_THRESHOLD: f32 = 36.0;
pub const SNAP_Y_THRESHOLD: f32 = 64.0;
/// 已吸附状态下，拖动偏离超过该距离即脱开（12px < 36px，构成迟滞，避免抖动）。
pub const DETACH_THRESHOLD: f32 = 12.0;
/// 位置连续几次轮询不变且鼠标左键未按下，才认为「停稳」可以吸附。
pub const STABLE_TICKS_TO_SNAP: u8 = 2;

/// 默认并排方向：右侧放得下优先放右；右侧不够放左侧；两侧都不够放更宽的一侧。
///
/// 因此主窗在屏幕左半部时副窗落在右边，主窗贴近屏幕右边缘（右侧空间不足）时
/// 自动落到左边，完全符合「根据主窗口位置自动计算左/右并排」。
pub fn choose_side(main: Rect, win_w: f32, visible: Rect) -> DockSide {
    let right_room = visible.right() - main.right();
    let left_room = main.x - visible.x;
    let fits_right = right_room >= win_w - 0.5;
    let fits_left = left_room >= win_w - 0.5;
    match (fits_right, fits_left) {
        (true, _) => DockSide::Right,
        (false, true) => DockSide::Left,
        (false, false) => {
            if right_room >= left_room {
                DockSide::Right
            } else {
                DockSide::Left
            }
        }
    }
}

/// 指定方向的并排目标位置：横向与主窗边紧贴，顶边对齐主窗顶边，再夹回可见工作区。
pub fn side_by_side_pos(
    side: DockSide,
    main: Rect,
    win_w: f32,
    win_h: f32,
    visible: Rect,
) -> (i32, i32) {
    let raw_x = match side {
        DockSide::Right => main.right(),
        DockSide::Left => main.x - win_w,
    };
    let max_x = (visible.right() - win_w).max(visible.x);
    let max_y = (visible.bottom() - win_h.min(visible.h)).max(visible.y);
    let x = raw_x.clamp(visible.x, max_x);
    let y = main.y.clamp(visible.y, max_y);
    (x.round() as i32, y.round() as i32)
}

/// 首次打开时的位置与方向。
pub fn initial_dock_pos(
    main: Rect,
    win_w: f32,
    win_h: f32,
    visible: Rect,
) -> ((i32, i32), DockSide) {
    let side = choose_side(main, win_w, visible);
    (side_by_side_pos(side, main, win_w, win_h, visible), side)
}

/// 找距离当前位置最近、且在磁吸阈值内的并排目标。不在任何阈值内返回 `None`。
pub fn snap_candidate(
    pos: (f32, f32),
    win_w: f32,
    win_h: f32,
    main: Rect,
    visible: Rect,
) -> Option<((i32, i32), DockSide)> {
    let mut best: Option<(f32, (i32, i32), DockSide)> = None;
    for side in [DockSide::Left, DockSide::Right] {
        let target = side_by_side_pos(side, main, win_w, win_h, visible);
        // 被屏幕边缘夹回后若与主窗横向重叠（窄屏/主窗太靠边），不算真正的并排目标，
        // 避免副窗在屏幕边缘吸附时反而盖住主窗。
        let tx = target.0 as f32;
        let overlaps_main = match side {
            DockSide::Left => tx + win_w > main.x + 1.0,
            DockSide::Right => tx < main.right() - 1.0,
        };
        if overlaps_main {
            continue;
        }
        let dx = (pos.0 - target.0 as f32).abs();
        let dy = (pos.1 - target.1 as f32).abs();
        if dx <= SNAP_X_THRESHOLD && dy <= SNAP_Y_THRESHOLD {
            let dist = dx + dy;
            if best.as_ref().is_none_or(|(d, _, _)| dist < *d) {
                best = Some((dist, target, side));
            }
        }
    }
    best.map(|(_, target, side)| (target, side))
}

/// 单个副窗口的吸附状态机（纯逻辑，不含定时器 / 句柄）。
///
/// - 鼠标左键按住（用户正在拖）：只更新记录，**绝不返回移动指令**，避免与系统模态
///   拖动循环抢光标。
/// - 松开且位置稳定 `STABLE_TICKS_TO_SNAP` 次后：
///   - 未吸附但靠近主窗左/右并排位置 → 吸附到精确并排位置并置为已吸附；
///   - 已吸附但位置偏离目标（例如主窗被拖走了）→ 回到并排目标（实现跟随主窗）；
///   - 已吸附但用户把窗口拉远超过 `DETACH_THRESHOLD` → 脱开为普通浮动窗口。
#[derive(Debug, Clone)]
pub struct DockMachine {
    pub docked: Option<DockSide>,
    last_pos: (i32, i32),
    stable: u8,
}

impl DockMachine {
    pub fn new(initial_side: DockSide, initial_pos: (i32, i32)) -> Self {
        Self {
            docked: Some(initial_side),
            last_pos: initial_pos,
            stable: 0,
        }
    }

    /// 初始不吸附的浮动窗口（如临时居中确认窗）：用户仍可自由拖动，靠近并排位置时照样磁吸。
    pub fn new_floating(initial_pos: (i32, i32)) -> Self {
        Self {
            docked: None,
            last_pos: initial_pos,
            stable: 0,
        }
    }

    /// 推进一步；若需要把副窗移到新位置，返回 `Some((x, y))`。
    pub fn tick(
        &mut self,
        pos: (i32, i32),
        win_w: f32,
        win_h: f32,
        main: Rect,
        visible: Rect,
        mouse_down: bool,
    ) -> Option<(i32, i32)> {
        let far_from_dock = |docked: DockSide| {
            let t = side_by_side_pos(docked, main, win_w, win_h, visible);
            (pos.0 - t.0).abs() as f32 > DETACH_THRESHOLD
                || (pos.1 - t.1).abs() as f32 > DETACH_THRESHOLD
        };

        if mouse_down {
            self.stable = 0;
            self.last_pos = pos;
            if let Some(side) = self.docked
                && far_from_dock(side)
            {
                self.docked = None;
            }
            return None;
        }

        if pos != self.last_pos {
            self.stable = 0;
            self.last_pos = pos;
            if let Some(side) = self.docked
                && far_from_dock(side)
            {
                self.docked = None;
            }
            return None;
        }

        self.stable = self.stable.saturating_add(1);

        if let Some(side) = self.docked {
            let target = side_by_side_pos(side, main, win_w, win_h, visible);
            if pos != target {
                self.last_pos = target;
                self.stable = 0;
                return Some(target);
            }
            return None;
        }

        if self.stable >= STABLE_TICKS_TO_SNAP
            && let Some((target, side)) =
                snap_candidate((pos.0 as f32, pos.1 as f32), win_w, win_h, main, visible)
        {
            self.docked = Some(side);
            self.last_pos = target;
            self.stable = 0;
            return Some(target);
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect::new(0.0, 0.0, 1920.0, 1040.0)
    }

    #[test]
    fn picks_right_when_main_is_on_left_half_and_left_when_near_right_edge() {
        let s = screen();
        // 主窗靠左：右侧空间充足 → 右并排
        let main_left = Rect::new(100.0, 120.0, 380.0, 640.0);
        let (pos, side) = initial_dock_pos(main_left, 460.0, 600.0, s);
        assert_eq!(side, DockSide::Right);
        assert_eq!(pos, (480, 120));

        // 主窗贴右边缘：右侧放不下 460px → 左并排
        let main_right = Rect::new(1500.0, 80.0, 380.0, 640.0);
        let (pos, side) = initial_dock_pos(main_right, 460.0, 600.0, s);
        assert_eq!(side, DockSide::Left);
        assert_eq!(pos, (1040, 80));
    }

    #[test]
    fn falls_back_to_roomier_side_and_clamps_inside_visible_area() {
        // 屏幕很窄：两侧都放不下完整窗口，选更宽一侧并夹进可见区
        let narrow = Rect::new(0.0, 0.0, 900.0, 700.0);
        let main = Rect::new(420.0, 650.0, 380.0, 640.0);
        let (pos, _side) = initial_dock_pos(main, 460.0, 600.0, narrow);
        assert!(pos.0 >= 0);
        assert!(pos.0 + 460 <= 900);
        assert!(pos.1 >= 0);
        assert!(pos.1 + 600 <= 700);
    }

    #[test]
    fn snap_candidate_only_fires_within_thresholds() {
        let s = screen();
        let main = Rect::new(800.0, 200.0, 380.0, 640.0);
        // 右并排目标 (1180, 200)：偏差 (20, -30) 在阈值内
        let hit = snap_candidate((1200.0, 170.0), 420.0, 480.0, main, s);
        assert_eq!(hit, Some(((1180, 200), DockSide::Right)));
        // 左并排目标 (800 - 420 = 380, 200)：偏差 (-20, 10) 在阈值内
        let hit_left = snap_candidate((360.0, 210.0), 420.0, 480.0, main, s);
        assert_eq!(hit_left, Some(((380, 200), DockSide::Left)));
        // 横向偏差 80px 超出阈值
        assert_eq!(snap_candidate((1260.0, 200.0), 420.0, 480.0, main, s), None);
        // 纵向偏差 90px 超出阈值
        assert_eq!(snap_candidate((1180.0, 290.0), 420.0, 480.0, main, s), None);
    }

    #[test]
    fn snap_skips_screen_clamped_target_that_would_overlap_main() {
        let s = screen();
        // 主窗贴左边缘 x=20：左目标 raw=-400 被夹回 0，宽 460 会压住主窗 [20,500] → 跳过左侧
        let main = Rect::new(20.0, 200.0, 480.0, 640.0);
        let hit = snap_candidate((5.0, 210.0), 460.0, 600.0, main, s);
        assert_eq!(hit, None);
        // 右侧并排目标 x = 20+480 = 500 不受影响
        let right_hit = snap_candidate((505.0, 210.0), 460.0, 600.0, main, s);
        assert_eq!(right_hit, Some(((500, 200), DockSide::Right)));
    }

    #[test]
    fn machine_never_moves_while_mouse_down_and_snaps_after_release() {
        let s = screen();
        let main = Rect::new(800.0, 200.0, 380.0, 640.0);
        let mut m = DockMachine::new(DockSide::Left, (300, 300));
        // 在阈值内但鼠标还按着：不动，也不解除吸附
        for _ in 0..10 {
            assert_eq!(m.tick((1185, 210), 420.0, 480.0, main, s, true), None);
        }
        // 松手第一、二拍：位置变化一拍记数，稳定两拍后吸附
        assert_eq!(m.tick((1185, 210), 420.0, 480.0, main, s, false), None);
        assert_eq!(
            m.tick((1185, 210), 420.0, 480.0, main, s, false),
            Some((1180, 200))
        );
        assert_eq!(m.docked, Some(DockSide::Right));
    }

    #[test]
    fn docked_window_follows_main_window_and_detaches_when_pulled_away() {
        let s = screen();
        let mut main = Rect::new(800.0, 200.0, 380.0, 640.0);
        let mut m = DockMachine::new(DockSide::Right, (1180, 200));
        // 已在目标位 → 不动
        assert_eq!(m.tick((1180, 200), 420.0, 480.0, main, s, false), None);
        // 主窗被拖动 → 副窗跟随到新的并排位置
        main.x = 820.0;
        assert_eq!(
            m.tick((1180, 200), 420.0, 480.0, main, s, false),
            Some((1200, 200))
        );
        assert_eq!(m.docked, Some(DockSide::Right));

        // 用户按住把副窗拉远 200px → 立即脱开
        assert_eq!(m.tick((1400, 500), 420.0, 480.0, main, s, true), None);
        assert_eq!(m.docked, None);
        // 松手后位置远离主窗，不磁吸，保持用户放下位置
        for _ in 0..6 {
            assert_eq!(m.tick((1400, 500), 420.0, 480.0, main, s, false), None);
        }

        // 再把主窗挪回 (800, 200)，手动拖回主窗左侧附近（左目标 x = 800-420 = 380，差 18px）
        // → 松手稳定后吸回左边
        main.x = 800.0;
        assert_eq!(m.tick((398, 215), 420.0, 480.0, main, s, true), None);
        assert_eq!(m.tick((398, 215), 420.0, 480.0, main, s, false), None);
        assert_eq!(
            m.tick((398, 215), 420.0, 480.0, main, s, false),
            Some((380, 200))
        );
        assert_eq!(m.docked, Some(DockSide::Left));
    }
}
