//! Native Win32 OLE Drag-Out Service (`CF_HDROP` `IDataObject` + `IDropSource` COM VTables).
//! Extracted from `modules/pocket.rs` (SRP) so drag-and-drop COM interop is reusable and isolated.

use std::ffi::c_void;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::{GUID, HRESULT, Interface};
use windows::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
    E_NOINTERFACE, E_NOTIMPL, E_POINTER, HGLOBAL, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_MOVE,
};
use windows::Win32::UI::Shell::DROPFILES;

const MK_LBUTTON_FLAG: u32 = 0x0001;
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const IID_IDROPSOURCE: GUID = GUID::from_u128(0x00000121_0000_0000_C000_000000000046);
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
