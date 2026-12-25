//! Native Win32 OLE Drag-Out Service (`CF_HDROP` `IDataObject` + `IDropSource` COM VTables).
//! Extracted from `modules/pocket.rs` (SRP) so drag-and-drop COM interop is reusable and isolated.

use std::ffi::c_void;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::{GUID, HRESULT, Interface};
use windows::Win32::Foundation::{
    GlobalFree, BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
    DV_E_FORMATETC, E_NOINTERFACE, E_NOTIMPL, E_POINTER, HGLOBAL, HWND, LPARAM, POINTL, S_FALSE,
    S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropTarget, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
};
use windows::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::win_utils::from_wide_nul;

const MK_LBUTTON_FLAG: u32 = 0x0001;
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const IID_IDROPSOURCE: GUID = GUID::from_u128(0x00000121_0000_0000_C000_000000000046);
const IID_IDROPTARGET: GUID = GUID::from_u128(0x00000122_0000_0000_C000_000000000046);
const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010E_0000_0000_C000_000000000046);

#[repr(C)]
struct DropSourceVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    query_continue_drag: unsafe extern "system" fn(*mut c_void, BOOL, u32) -> HRESULT,
    give_feedback: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
}

#[repr(C)]
struct RawDropSource {
    vtbl: &'static DropSourceVtbl,
    refs: AtomicU32,
}

static DROP_SOURCE_VTBL: DropSourceVtbl = DropSourceVtbl {
    query_interface: ds_qi,
    add_ref: ds_add_ref,
    release: ds_release,
    query_continue_drag: ds_query_continue,
    give_feedback: ds_give_feedback,
};

unsafe extern "system" fn ds_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    let iid = *riid;
    if iid == IID_IUNKNOWN || iid == IID_IDROPSOURCE {
        *ppv = this;
        ds_add_ref(this);
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn ds_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const RawDropSource))
        .refs
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

unsafe extern "system" fn ds_release(this: *mut c_void) -> u32 {
    let prev = (*(this as *const RawDropSource))
        .refs
        .fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(this as *mut RawDropSource));
    }
    prev - 1
}

unsafe extern "system" fn ds_query_continue(
    _this: *mut c_void,
    esc: BOOL,
    key_state: u32,
) -> HRESULT {
    if esc.as_bool() {
        DRAGDROP_S_CANCEL
    } else if (key_state & MK_LBUTTON_FLAG) == 0 {
        DRAGDROP_S_DROP
    } else {
        S_OK
    }
}

unsafe extern "system" fn ds_give_feedback(_this: *mut c_void, _effect: u32) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

#[repr(C)]
struct DataObjectVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_data_here:
        unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
    get_canonical:
        unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut FORMATETC) -> HRESULT,
    set_data:
        unsafe extern "system" fn(*mut c_void, *const FORMATETC, *const STGMEDIUM, BOOL) -> HRESULT,
    enum_format_etc: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
    d_advise: unsafe extern "system" fn(
        *mut c_void,
        *const FORMATETC,
        u32,
        *mut c_void,
        *mut u32,
    ) -> HRESULT,
    d_unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    enum_d_advise: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct RawFileDataObject {
    vtbl: &'static DataObjectVtbl,
    refs: AtomicU32,
    paths: Vec<String>,
}

static DATA_OBJ_VTBL: DataObjectVtbl = DataObjectVtbl {
    query_interface: do_qi,
    add_ref: do_add_ref,
    release: do_release,
    get_data: do_get_data,
    get_data_here: do_not_impl_2,
    query_get_data: do_query_get_data,
    get_canonical: do_get_canonical,
    set_data: do_not_impl_set,
    enum_format_etc: do_not_impl_enum,
    d_advise: do_not_impl_adv,
    d_unadvise: do_not_impl_unadv,
    enum_d_advise: do_not_impl_enum_adv,
};

fn build_hdrop_for_paths(paths: &[String]) -> Option<HGLOBAL> {
    let mut wide_chars: Vec<u16> = Vec::new();
    for p in paths {
        wide_chars.extend(p.encode_utf16());
        wide_chars.push(0);
    }
    wide_chars.push(0);

    let hdr_sz = std::mem::size_of::<DROPFILES>();
    let total = hdr_sz + wide_chars.len() * 2;
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total).ok()?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return None;
        }
        let df = DROPFILES {
            pFiles: hdr_sz as u32,
            pt: windows::Win32::Foundation::POINT { x: 0, y: 0 },
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        copy_nonoverlapping(&df as *const _ as *const u8, ptr, hdr_sz);
        copy_nonoverlapping(
            wide_chars.as_ptr() as *const u8,
            ptr.add(hdr_sz),
            wide_chars.len() * 2,
        );
        let _ = GlobalUnlock(hmem);
        Some(hmem)
    }
}

unsafe extern "system" fn do_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    let iid = *riid;
    if iid == IID_IUNKNOWN || iid == IID_IDATAOBJECT {
        *ppv = this;
        do_add_ref(this);
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn do_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const RawFileDataObject))
        .refs
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

unsafe extern "system" fn do_release(this: *mut c_void) -> u32 {
    let prev = (*(this as *const RawFileDataObject))
        .refs
        .fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(this as *mut RawFileDataObject));
    }
    prev - 1
}

unsafe extern "system" fn do_query_get_data(_this: *mut c_void, pfe: *const FORMATETC) -> HRESULT {
    if pfe.is_null() {
        return DV_E_FORMATETC;
    }
    let fe = &*pfe;
    if fe.cfFormat == CF_HDROP.0
        && fe.dwAspect == DVASPECT_CONTENT.0
        && (fe.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
    {
        S_OK
    } else {
        DV_E_FORMATETC
    }
}

unsafe extern "system" fn do_get_data(
    this: *mut c_void,
    pfe: *const FORMATETC,
    pmed: *mut STGMEDIUM,
) -> HRESULT {
    if pfe.is_null() || pmed.is_null() {
        return E_POINTER;
    }
    if do_query_get_data(this, pfe) != S_OK {
        return DV_E_FORMATETC;
    }
    let obj = &*(this as *const RawFileDataObject);
    let Some(hmem) = build_hdrop_for_paths(&obj.paths) else {
        return DV_E_FORMATETC;
    };
    *pmed = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: hmem },
        pUnkForRelease: std::mem::ManuallyDrop::new(None),
    };
    S_OK
}

unsafe extern "system" fn do_get_canonical(
    _this: *mut c_void,
    _pin: *const FORMATETC,
    pout: *mut FORMATETC,
) -> HRESULT {
    if !pout.is_null() {
        (*pout).ptd = null_mut();
    }
    S_FALSE
}

unsafe extern "system" fn do_not_impl_2(
    _: *mut c_void,
    _: *const FORMATETC,
    _: *mut STGMEDIUM,
) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_set(
    _: *mut c_void,
    _: *const FORMATETC,
    _: *const STGMEDIUM,
    _: BOOL,
) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_enum(
    _: *mut c_void,
    _: u32,
    pp: *mut *mut c_void,
) -> HRESULT {
    if !pp.is_null() {
        *pp = null_mut();
    }
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_adv(
    _: *mut c_void,
    _: *const FORMATETC,
    _: u32,
    _: *mut c_void,
    _: *mut u32,
) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_unadv(_: *mut c_void, _: u32) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_enum_adv(_: *mut c_void, pp: *mut *mut c_void) -> HRESULT {
    if !pp.is_null() {
        *pp = null_mut();
    }
    E_NOTIMPL
}

/// Initiates a synchronous Win32 OLE drag-and-drop operation for the provided file paths.
pub fn start_ole_drag_files(paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    unsafe {
        let raw_do = Box::into_raw(Box::new(RawFileDataObject {
            vtbl: &DATA_OBJ_VTBL,
            refs: AtomicU32::new(1),
            paths,
        })) as *mut c_void;
        let raw_ds = Box::into_raw(Box::new(RawDropSource {
            vtbl: &DROP_SOURCE_VTBL,
            refs: AtomicU32::new(1),
        })) as *mut c_void;

        let data_obj = IDataObject::from_raw(raw_do);
        let drop_src = IDropSource::from_raw(raw_ds);
        let mut effect = DROPEFFECT(0);
        let _ = DoDragDrop(
            &data_obj,
            &drop_src,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        );
    }
}

// ============================================================================
// Native Win32 OLE `IDropTarget` (`CF_HDROP` file-only drag sensor)
// ============================================================================

#[repr(C)]
struct DropTargetVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    drag_enter:
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    drop: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

#[repr(C)]
struct RawFileDropTarget {
    vtbl: &'static DropTargetVtbl,
    refs: AtomicU32,
    has_files: AtomicBool,
    notify_hwnd: isize,
    msg_drag_enter: u32,
    msg_files_dropped: u32,
    dropped_slot: Arc<Mutex<Vec<String>>>,
}

static DROP_TARGET_VTBL: DropTargetVtbl = DropTargetVtbl {
    query_interface: dt_qi,
    add_ref: dt_add_ref,
    release: dt_release,
    drag_enter: dt_drag_enter,
    drag_over: dt_drag_over,
    drag_leave: dt_drag_leave,
    drop: dt_drop,
};

fn hdrop_format_etc() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

unsafe extern "system" fn dt_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    let iid = *riid;
    if iid == IID_IUNKNOWN || iid == IID_IDROPTARGET {
        *ppv = this;
        dt_add_ref(this);
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn dt_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const RawFileDropTarget))
        .refs
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

unsafe extern "system" fn dt_release(this: *mut c_void) -> u32 {
    let prev = (*(this as *const RawFileDropTarget))
        .refs
        .fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(this as *mut RawFileDropTarget));
    }
    prev - 1
}

unsafe extern "system" fn dt_drag_enter(
    this: *mut c_void,
    p_data_obj: *mut c_void,
    _key_state: u32,
    _pt: POINTL,
    pdw_effect: *mut u32,
) -> HRESULT {
    let me = &*(this as *const RawFileDropTarget);
    let mut is_file_drag = false;
    if !p_data_obj.is_null() {
        let data_obj = std::mem::ManuallyDrop::new(IDataObject::from_raw(p_data_obj));
        let fmt = hdrop_format_etc();
        if data_obj.QueryGetData(&fmt) == S_OK {
            is_file_drag = true;
        }
    }
    me.has_files.store(is_file_drag, Ordering::Relaxed);
    if !pdw_effect.is_null() {
        *pdw_effect = if is_file_drag { DROPEFFECT_COPY.0 } else { 0 };
    }
    if is_file_drag && me.notify_hwnd != 0 {
        let _ = PostMessageW(
            HWND(me.notify_hwnd as *mut c_void),
            me.msg_drag_enter,
            WPARAM(0),
            LPARAM(0),
        );
    }
    S_OK
}

unsafe extern "system" fn dt_drag_over(
    this: *mut c_void,
    _key_state: u32,
    _pt: POINTL,
    pdw_effect: *mut u32,
) -> HRESULT {
    let me = &*(this as *const RawFileDropTarget);
    if !pdw_effect.is_null() {
        *pdw_effect = if me.has_files.load(Ordering::Relaxed) {
            DROPEFFECT_COPY.0
        } else {
            0
        };
    }
    S_OK
}

unsafe extern "system" fn dt_drag_leave(this: *mut c_void) -> HRESULT {
    let me = &*(this as *const RawFileDropTarget);
    me.has_files.store(false, Ordering::Relaxed);
    S_OK
}

unsafe extern "system" fn dt_drop(
    this: *mut c_void,
    p_data_obj: *mut c_void,
    _key_state: u32,
    _pt: POINTL,
    pdw_effect: *mut u32,
) -> HRESULT {
    let me = &*(this as *const RawFileDropTarget);
    me.has_files.store(false, Ordering::Relaxed);
    let mut paths: Vec<String> = Vec::new();
    if !p_data_obj.is_null() {
        let data_obj = std::mem::ManuallyDrop::new(IDataObject::from_raw(p_data_obj));
        let fmt = hdrop_format_etc();
        if let Ok(mut med) = data_obj.GetData(&fmt) {
            if med.tymed == TYMED_HGLOBAL.0 as u32 {
                let hglobal = med.u.hGlobal;
                if !hglobal.is_invalid() {
                    let hdrop = HDROP(hglobal.0);
                    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                    for i in 0..count {
                        let len = DragQueryFileW(hdrop, i, None);
                        if len > 0 {
                            let mut buf = vec![0u16; (len as usize) + 2];
                            DragQueryFileW(hdrop, i, Some(&mut buf));
                            let p = from_wide_nul(&buf);
                            if !p.is_empty() {
                                paths.push(p);
                            }
                        }
                    }
                }
            }
            ReleaseStgMedium(&mut med);
        }
    }
    if !pdw_effect.is_null() {
        *pdw_effect = if paths.is_empty() { 0 } else { DROPEFFECT_COPY.0 };
    }
    if !paths.is_empty() && me.notify_hwnd != 0 {
        if let Ok(mut guard) = me.dropped_slot.lock() {
            guard.extend(paths);
        }
        let _ = PostMessageW(
            HWND(me.notify_hwnd as *mut c_void),
            me.msg_files_dropped,
            WPARAM(0),
            LPARAM(0),
        );
    }
    S_OK
}

/// Registers an OLE `IDropTarget` on `strip_hwnd` that ONLY triggers on real `CF_HDROP` file drags.
pub fn register_file_drop_target(
    strip_hwnd: HWND,
    notify_hwnd: HWND,
    msg_drag_enter: u32,
    msg_files_dropped: u32,
    dropped_slot: Arc<Mutex<Vec<String>>>,
) -> bool {
    if strip_hwnd.0.is_null() {
        return false;
    }
    unsafe {
        let raw_dt = Box::into_raw(Box::new(RawFileDropTarget {
            vtbl: &DROP_TARGET_VTBL,
            refs: AtomicU32::new(1),
            has_files: AtomicBool::new(false),
            notify_hwnd: notify_hwnd.0 as isize,
            msg_drag_enter,
            msg_files_dropped,
            dropped_slot,
        })) as *mut c_void;
        let target = IDropTarget::from_raw(raw_dt);
        RegisterDragDrop(strip_hwnd, &target).is_ok()
    }
}

pub fn revoke_file_drop_target(strip_hwnd: HWND) {
    if !strip_hwnd.0.is_null() {
        unsafe {
            let _ = RevokeDragDrop(strip_hwnd);
        }
    }
}
