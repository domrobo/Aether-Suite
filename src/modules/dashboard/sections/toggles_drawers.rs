//! Wi-Fi, Bluetooth, Audio output toggles & expandable Wi-Fi/BT drawers `DashboardSection`.

use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, Pen, RectF, RectI, SolidBrush, StringFormat,
    STRING_ALIGN_CENTER, STRING_ALIGN_FAR, STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::modules::dashboard::model::{DashHitMap, DrawerState};
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::ui_icons::{draw_line_icon, LineIcon};
use crate::win_utils::scale;

pub struct TogglesDrawersSection;

impl DashboardSection for TogglesDrawersSection {
    fn id(&self) -> &'static str {
        "toggles"
    }

    fn measure_height(&self, vm: &DashboardViewModel, dpi: f32) -> i32 {
        let mut h = scale(44.0, dpi);
        if vm.state.drawer != DrawerState::Closed {
            h += scale(154.0, dpi);
        }
        h
    }

    fn render(
        &self,
        g: &Graphics,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let th = ctx.th;
        let dpi = st.dpi;
        let s = |v: f32| scale(v, dpi);

        let r = RectI::new(rect.x, rect.y, rect.width, s(36.0));
        let gap = s(7.0);
        let w_wifi = s(102.0);
        let bt_bat_badge = st
            .bt_devices
            .iter()
            .find(|d| d.connected && d.battery_pct.is_some())
            .and_then(|d| d.battery_pct);
        let w_bt = if bt_bat_badge.is_some() {
            s(110.0)
        } else {
            s(94.0)
        };
        let w_audio = (r.width - w_wifi - w_bt - gap * 2).max(s(86.0));
        let bt_lbl = match bt_bat_badge {
            Some(p) => format!("BT {}%", p),
            None => "BT".to_string(),
        };

        let pills = [
            (
                RectI::new(r.x, r.y, w_wifi, r.height),
                LineIcon::Wifi,
                "Wi-Fi".to_string(),
                st.radios.wifi_on,
                40,
                true,
                st.wifi_drawer_open(),
            ),
            (
                RectI::new(r.x + w_wifi + gap, r.y, w_bt, r.height),
                LineIcon::Bluetooth,
                bt_lbl,
                st.radios.bt_on,
                41,
                true,
                st.bt_drawer_open(),
            ),
            (
                RectI::new(r.x + w_wifi + w_bt + gap * 2, r.y, w_audio, r.height),
                LineIcon::Headphones,
                st.audio_device.clone(),
                false,
                42,
                false,
                false,
            ),
        ];

        let f_lbl = Font::new("Segoe UI Semibold", 7.8);
        let f_chev = Font::new("Segoe UI Semibold", 8.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        for (i, (pr, icon, lbl, active, hid, expandable, expanded)) in pills.iter().enumerate() {
            let exp_w = if *expandable { s(24.0) } else { 0 };
            let toggle_r = RectI::new(pr.x, pr.y, pr.width - exp_w, pr.height);
            hits.r_sys_toggles[i] = toggle_r;
            if *expandable {
                hits.r_sys_expand[i] = RectI::new(pr.right() - exp_w, pr.y, exp_w, pr.height);
            }
            let hov_tog = st.hover_id == *hid;
            let hov_exp = *expandable && st.hover_id == (43 + i as i32);
            let hov = hov_tog || hov_exp;

            if let Some(p) = GraphicsPath::round_rect(*pr, s(10.0)) {
                if *active || *expanded {
                    let bg = SolidBrush::new(Color::argb(
                        if hov { 108 } else { 84 },
                        th.accent1.r(),
                        th.accent1.g(),
                        th.accent1.b(),
                    ));
                    g.fill_path(&bg, &p);
                    let rim = Pen::new(
                        Color::argb(145, th.accent1.r(), th.accent1.g(), th.accent1.b()),
                        1.0,
                    );
                    g.draw_path(&rim, &p);
                } else {
                    let bg = SolidBrush::new(Color::argb(if hov { 44 } else { 22 }, 255, 255, 255));
                    g.fill_path(&bg, &p);
                    let rim = Pen::new(Color::argb(if hov { 72 } else { 32 }, 255, 255, 255), 1.0);
                    g.draw_path(&rim, &p);
                }
            }

            let ico_sz = s(15.0);
            let ico_r = RectI::new(
                pr.x + s(8.0),
                pr.y + (pr.height - ico_sz) / 2,
                ico_sz,
                ico_sz,
            );
            let col = if *active || *expanded {
                Color::WHITE
            } else {
                Color::rgb(228, 232, 240)
            };
            draw_line_icon(g, *icon, ico_r, col, dpi);
            let sb = SolidBrush::new(col);
            g.draw_string(
                lbl,
                &f_lbl,
                &sb,
                RectF::new(
                    (ico_r.right() + s(6.0)) as f32,
                    pr.y as f32,
                    (toggle_r.right() - ico_r.right() - s(8.0)) as f32,
                    pr.height as f32,
                ),
                &sf_l,
            );

            if *expandable {
                let div_x = pr.right() - exp_w;
                let div_pen = Pen::new(Color::argb(75, 255, 255, 255), 1.0);
                g.draw_line(
                    &div_pen,
                    div_x as f32,
                    (pr.y + s(7.0)) as f32,
                    div_x as f32,
                    (pr.bottom() - s(7.0)) as f32,
                );
                let exp_r = hits.r_sys_expand[i];
                if hov_exp {
                    if let Some(ep) = GraphicsPath::round_rect(
                        RectI::new(exp_r.x + 2, exp_r.y + 2, exp_r.width - 4, exp_r.height - 4),
                        s(8.0),
                    ) {
                        let eb = SolidBrush::new(Color::argb(46, 255, 255, 255));
                        g.fill_path(&eb, &ep);
                    }
                }
                let chev = if *expanded { "▴" } else { "›" };
                g.draw_string(chev, &f_chev, &sb, RectF::from_rect(exp_r), &sf_c);
            }
        }

        let dy = rect.y + s(44.0);
        let dh = s(146.0);
        let dr = RectI::new(rect.x, dy, rect.width, dh);
        match st.drawer {
            DrawerState::Wifi => draw_wifi_drawer(g, ctx, hits, dr),
            DrawerState::Bluetooth => draw_bt_drawer(g, ctx, hits, dr),
            DrawerState::Closed => {}
        }
    }
}

fn draw_wifi_drawer(g: &Graphics, ctx: &SectionRenderCtx<'_>, hits: &mut DashHitMap, r: RectI) {
    let st = &ctx.vm.state;
    let th = ctx.th;
    let s = |v: f32| scale(v, st.dpi);
    draw_sub_glass(g, th, r, s(14.0));
    let lang = st.lang();
    let f_hdr = Font::new("Segoe UI Semibold", 7.6);
    let f_item = Font::new("Segoe UI Semibold", 7.8);
    let f_sub = Font::new("Segoe UI", 7.2);
    let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
    let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);
    let wb = SolidBrush::new(Color::WHITE);
    let sub = SolidBrush::new(th.text_sub);

    let hdr_r = RectI::new(r.x + s(10.0), r.y + s(5.0), r.width - s(20.0), s(16.0));
    g.draw_string(
        tr(lang, "Доступні мережі Wi-Fi", "Available Wi-Fi Networks"),
        &f_hdr,
        &sub,
        RectF::from_rect(hdr_r),
        &sf_l,
    );

    let row_h = s(22.0);
    let mut ry = r.y + s(24.0);
    if st.wifi_networks.is_empty() {
        g.draw_string(
            tr(
                lang,
                "Мереж не знайдено або Wi-Fi вимкнено",
                "No networks found or Wi-Fi is off",
            ),
            &f_sub,
            &sub,
            RectF::new(
                (r.x + s(10.0)) as f32,
                (ry + s(18.0)) as f32,
                (r.width - s(20.0)) as f32,
                s(22.0) as f32,
            ),
            &sf_l,
        );
    } else {
        for (i, net) in st.wifi_networks.iter().take(4).enumerate() {
            let rr = RectI::new(r.x + s(8.0), ry, r.width - s(16.0), row_h);
            hits.r_drawer_items.push(rr);
            let hov = st.hover_id == (60 + i as i32);
            if net.connected || hov {
                if let Some(p) = GraphicsPath::round_rect(rr, s(8.0)) {
                    let bg = SolidBrush::new(if net.connected {
                        Color::argb(
                            if hov { 95 } else { 68 },
                            th.accent1.r(),
                            th.accent1.g(),
                            th.accent1.b(),
                        )
                    } else {
                        Color::argb(38, 255, 255, 255)
                    });
                    g.fill_path(&bg, &p);
                }
            }
            let title = net.ssid.as_str();
            g.draw_string(
                title,
                &f_item,
                &wb,
                RectF::new(
                    (rr.x + s(8.0)) as f32,
                    rr.y as f32,
                    (rr.width - s(82.0)) as f32,
                    rr.height as f32,
                ),
                &sf_l,
            );
            let status = if net.connected {
                format!("● {}%", net.signal_pct)
            } else {
                format!("{}%", net.signal_pct)
            };
            g.draw_string(
                &status,
                &f_sub,
                if net.connected { &wb } else { &sub },
                RectF::new(
                    (rr.right() - s(72.0)) as f32,
                    rr.y as f32,
                    s(64.0) as f32,
                    rr.height as f32,
                ),
                &sf_r,
            );
            ry += row_h + s(2.0);
        }
    }

    let foot_r = RectI::new(r.x + s(8.0), r.bottom() - s(24.0), r.width - s(16.0), s(19.0));
    hits.r_drawer_settings = foot_r;
    if st.hover_id == 79 {
        if let Some(p) = GraphicsPath::round_rect(foot_r, s(7.0)) {
            let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
            g.fill_path(&hb, &p);
        }
    }
    g.draw_string(
        tr(lang, "Усі налаштування Wi-Fi ↗", "All Wi-Fi Settings ↗"),
        &f_sub,
        &sub,
        RectF::new(
            (foot_r.x + s(8.0)) as f32,
            foot_r.y as f32,
            (foot_r.width - s(16.0)) as f32,
            foot_r.height as f32,
        ),
        &sf_l,
    );
}

fn draw_bt_drawer(g: &Graphics, ctx: &SectionRenderCtx<'_>, hits: &mut DashHitMap, r: RectI) {
    let st = &ctx.vm.state;
    let th = ctx.th;
    let s = |v: f32| scale(v, st.dpi);
    draw_sub_glass(g, th, r, s(14.0));
    let lang = st.lang();
    let f_hdr = Font::new("Segoe UI Semibold", 7.6);
    let f_item = Font::new("Segoe UI Semibold", 7.8);
    let f_sub = Font::new("Segoe UI", 7.2);
    let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
    let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);
    let wb = SolidBrush::new(Color::WHITE);
    let sub = SolidBrush::new(th.text_sub);

    let hdr_r = RectI::new(r.x + s(10.0), r.y + s(5.0), r.width - s(20.0), s(16.0));
    g.draw_string(
        tr(lang, "Пристрої Bluetooth та батарея", "Bluetooth Devices & Battery"),
        &f_hdr,
        &sub,
        RectF::from_rect(hdr_r),
        &sf_l,
    );

    let row_h = s(22.0);
    let mut ry = r.y + s(24.0);
    if st.bt_devices.is_empty() {
        g.draw_string(
            tr(
                lang,
                "Спарених пристроїв не знайдено",
                "No paired Bluetooth devices found",
            ),
            &f_sub,
            &sub,
            RectF::new(
                (r.x + s(10.0)) as f32,
                (ry + s(18.0)) as f32,
                (r.width - s(20.0)) as f32,
                s(22.0) as f32,
            ),
            &sf_l,
        );
    } else {
        for (i, dev) in st.bt_devices.iter().take(4).enumerate() {
            let rr = RectI::new(r.x + s(8.0), ry, r.width - s(16.0), row_h);
            hits.r_drawer_items.push(rr);
            let hov = st.hover_id == (60 + i as i32);
            if dev.connected || hov {
                if let Some(p) = GraphicsPath::round_rect(rr, s(8.0)) {
                    let bg = SolidBrush::new(if dev.connected {
                        Color::argb(
                            if hov { 95 } else { 68 },
                            th.accent1.r(),
                            th.accent1.g(),
                            th.accent1.b(),
                        )
                    } else {
                        Color::argb(38, 255, 255, 255)
                    });
                    g.fill_path(&bg, &p);
                }
            }
            g.draw_string(
                &dev.name,
                &f_item,
                &wb,
                RectF::new(
                    (rr.x + s(8.0)) as f32,
                    rr.y as f32,
                    (rr.width - s(104.0)) as f32,
                    rr.height as f32,
                ),
                &sf_l,
            );
            let status = match (dev.connected, dev.battery_pct) {
                (true, Some(p)) => format!("● {}%", p),
                (true, None) => tr(lang, "● Підкл.", "● Connected").to_string(),
                (false, Some(p)) => format!("{}%", p),
                (false, None) => tr(lang, "Спарено", "Paired").to_string(),
            };
            g.draw_string(
                &status,
                &f_sub,
                if dev.connected { &wb } else { &sub },
                RectF::new(
                    (rr.right() - s(96.0)) as f32,
                    rr.y as f32,
                    s(88.0) as f32,
                    rr.height as f32,
                ),
                &sf_r,
            );
            ry += row_h + s(2.0);
        }
    }

    let foot_r = RectI::new(r.x + s(8.0), r.bottom() - s(24.0), r.width - s(16.0), s(19.0));
    hits.r_drawer_settings = foot_r;
    if st.hover_id == 79 {
        if let Some(p) = GraphicsPath::round_rect(foot_r, s(7.0)) {
            let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
            g.fill_path(&hb, &p);
        }
    }
    g.draw_string(
        tr(lang, "Усі пристрої Bluetooth ↗", "All Bluetooth Settings ↗"),
        &f_sub,
        &sub,
        RectF::new(
            (foot_r.x + s(8.0)) as f32,
            foot_r.y as f32,
            (foot_r.width - s(16.0)) as f32,
            foot_r.height as f32,
        ),
        &sf_l,
    );
}
