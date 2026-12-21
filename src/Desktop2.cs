using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Win32;

namespace AetherDesktop2
{
    public class VeilConfig
    {
        public bool SingleClickLaunch { get; set; }
        public int GlassTintIndex { get; set; }
        public int BackdropAlpha { get; set; }
        public bool TopEdgeTriggerEnabled { get; set; }
        public bool GridSnapMode { get; set; }

        public VeilConfig()
        {
            SingleClickLaunch = false;
            GlassTintIndex = 0;
            BackdropAlpha = 135;
            TopEdgeTriggerEnabled = true;
            GridSnapMode = true;
        }
    }

    public class SavedIconPos
    {
        public string Key { get; set; }
        public int PhysX { get; set; }
        public int PhysY { get; set; }
    }

    public class CachedLayoutItem
    {
        public string Key { get; set; }
        public string DisplayName { get; set; }
        public string ParsingPath { get; set; }
        public int PhysX { get; set; }
        public int PhysY { get; set; }
        public string IconPngName { get; set; }
    }

    public class CachedLayoutFile
    {
        public int GridOriginX { get; set; }
        public int GridOriginY { get; set; }
        public int GridStepX { get; set; }
        public int GridStepY { get; set; }
        public List<CachedLayoutItem> Items { get; set; }
    }

    public class SpatialDesktopItem
    {
        public string Key;
        public string DisplayName;
        public string ParsingPath;
        public int PhysX;
        public int PhysY;
        public string IconPngName;
        public Bitmap IconBitmap;
        public Rectangle HitRect;
    }

    internal static class Win32
    {
        public const int GWL_EXSTYLE = -20;
        public const int WS_EX_LAYERED = 0x00080000;
        public const int WS_EX_TOOLWINDOW = 0x00000080;
        public const int WS_EX_TOPMOST = 0x00000008;
        public const int WS_EX_NOACTIVATE = 0x08000000;

        public const int WM_HOTKEY = 0x0312;
        public const int WM_NCHITTEST = 0x0084;
        public const int WM_ACTIVATE = 0x0006;
        public const int WA_INACTIVE = 0;

        public const uint MOD_ALT = 0x0001;
        public const uint VK_OEM_3 = 0xC0;

        public static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);
        public const uint SWP_NOSIZE = 0x0001;
        public const uint SWP_NOMOVE = 0x0002;
        public const uint SWP_NOZORDER = 0x0004;
        public const uint SWP_NOACTIVATE = 0x0010;
        public const uint SWP_SHOWWINDOW = 0x0040;
        public const uint SWP_HIDEWINDOW = 0x0080;

        public const byte AC_SRC_OVER = 0x00;
        public const byte AC_SRC_ALPHA = 0x01;
        public const int ULW_ALPHA = 0x00000002;

        [StructLayout(LayoutKind.Sequential)]
        public struct POINT { public int X; public int Y; }

        [StructLayout(LayoutKind.Sequential)]
        public struct SIZE { public int cx; public int cy; }

        [StructLayout(LayoutKind.Sequential, Pack = 1)]
        public struct BLENDFUNCTION
        {
            public byte BlendOp;
            public byte BlendFlags;
            public byte SourceConstantAlpha;
            public byte AlphaFormat;
        }

        [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr hWnd, int nIndex);
        [DllImport("user32.dll")] public static extern int SetWindowLong(IntPtr hWnd, int nIndex, int dwNewLong);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);
        [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr hWnd, int id);
        [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll", CharSet = CharSet.Auto)] public static extern uint RegisterWindowMessage(string lpString);
        [DllImport("user32.dll")] public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
        [DllImport("user32.dll")] public static extern IntPtr FindWindowEx(IntPtr hwndParent, IntPtr hwndChildAfter, string lpszClass, string lpszWindow);
        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
        [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hWnd);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextLength(IntPtr hWnd);

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT { public int Left, Top, Right, Bottom; }

        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

        [DllImport("dwmapi.dll")]
        public static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out int pvAttribute, int cbAttribute);

        public delegate void WinEventDelegate(IntPtr hWinEventHook, uint eventType, IntPtr hwnd, int idObject, int idChild, uint dwEventThread, uint dwmsEventTime);

        [DllImport("user32.dll")]
        public static extern IntPtr SetWinEventHook(uint eventMin, uint eventMax, IntPtr hmodWinEventProc, WinEventDelegate lpfnWinEventProc, uint idProcess, uint idThread, uint dwFlags);

        [DllImport("user32.dll")]
        public static extern bool UnhookWinEvent(IntPtr hWinEventHook);

        public const uint WINEVENT_OUTOFCONTEXT = 0x0000;
        public const uint WINEVENT_SKIPOWNPROCESS = 0x0002;

        public static IntPtr GetDesktopHostWindow()
        {
            IntPtr progman = FindWindow("Progman", null);
            IntPtr dv = FindWindowEx(progman, IntPtr.Zero, "SHELLDLL_DefView", null);
            if (dv != IntPtr.Zero) return progman;
            IntPtr host = progman;
            EnumWindows(delegate(IntPtr h, IntPtr l)
            {
                IntPtr x = FindWindowEx(h, IntPtr.Zero, "SHELLDLL_DefView", null);
                if (x != IntPtr.Zero) { host = h; return false; }
                return true;
            }, IntPtr.Zero);
            return host;
        }

        // Returns true ONLY when no normal user app window is open above the Desktop surface (e.g. Win+D or all windows minimized)
        public static bool IsCleanDesktopVisible(IntPtr ignoreHwnd1, IntPtr ignoreHwnd2, int screenW, int screenH)
        {
            IntPtr deskHost = GetDesktopHostWindow();
            bool hasBlockingAppWindow = false;
            StringBuilder sbCls = new StringBuilder(128);

            EnumWindows(delegate(IntPtr hwnd, IntPtr l)
            {
                if (hwnd == deskHost)
                {
                    // Reached the Desktop layer in Z-order without finding any open app window above it!
                    return false;
                }
                if (hwnd == ignoreHwnd1 || hwnd == ignoreHwnd2) return true;
                if (!IsWindowVisible(hwnd) || IsIconic(hwnd)) return true;

                int cloaked = 0;
                if (DwmGetWindowAttribute(hwnd, 14 /* DWMWA_CLOAKED */, out cloaked, 4) == 0 && cloaked != 0)
                    return true;

                int ex = GetWindowLong(hwnd, GWL_EXSTYLE);
                if ((ex & WS_EX_TOOLWINDOW) != 0 || (ex & WS_EX_NOACTIVATE) != 0) return true;

                sbCls.Length = 0;
                GetClassName(hwnd, sbCls, 128);
                string cls = sbCls.ToString();
                if (cls == "Progman" || cls == "WorkerW" || cls == "Shell_TrayWnd" ||
                    cls == "Shell_SecondaryTrayWnd" || cls == "Windows.UI.Core.CoreWindow" ||
                    cls == "XamlExplorerHostIslandWindow")
                    return true;

                RECT r;
                if (!GetWindowRect(hwnd, out r)) return true;
                int w = r.Right - r.Left;
                int h = r.Bottom - r.Top;
                if (w < 180 || h < 140) return true;

                // Must actually intersect the primary screen working area
                if (r.Right <= 20 || r.Bottom <= 20 || r.Left >= screenW - 20 || r.Top >= screenH - 40)
                    return true;

                if (GetWindowTextLength(hwnd) == 0) return true;

                hasBlockingAppWindow = true;
                return false;
            }, IntPtr.Zero);

            return !hasBlockingAppWindow;
        }

        [DllImport("user32.dll", SetLastError = true)] public static extern bool DestroyIcon(IntPtr hIcon);

        [DllImport("user32.dll", ExactSpelling = true, SetLastError = true)]
        public static extern bool UpdateLayeredWindow(IntPtr hwnd, IntPtr hdcDst, ref POINT pptDst, ref SIZE psize,
            IntPtr hdcSrc, ref POINT pptSrc, int crKey, ref BLENDFUNCTION pblend, int dwFlags);

        [DllImport("user32.dll", ExactSpelling = true, SetLastError = true)]
        public static extern IntPtr GetDC(IntPtr hWnd);

        [DllImport("user32.dll", ExactSpelling = true)]
        public static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);

        [DllImport("gdi32.dll", ExactSpelling = true, SetLastError = true)]
        public static extern IntPtr CreateCompatibleDC(IntPtr hDC);

        [DllImport("gdi32.dll", ExactSpelling = true, SetLastError = true)]
        public static extern bool DeleteDC(IntPtr hdc);

        [DllImport("gdi32.dll", ExactSpelling = true)]
        public static extern IntPtr SelectObject(IntPtr hDC, IntPtr hObject);

        [DllImport("gdi32.dll", ExactSpelling = true, SetLastError = true)]
        public static extern bool DeleteObject(IntPtr hObject);

        public static void SetLayeredBitmap(IntPtr hwnd, Bitmap bmp, int left, int top)
        {
            if (hwnd == IntPtr.Zero || bmp == null) return;
            IntPtr screenDc = GetDC(IntPtr.Zero);
            IntPtr memDc = CreateCompatibleDC(screenDc);
            IntPtr hBitmap = IntPtr.Zero;
            IntPtr oldBitmap = IntPtr.Zero;
            try
            {
                hBitmap = bmp.GetHbitmap(Color.FromArgb(0));
                oldBitmap = SelectObject(memDc, hBitmap);

                SIZE size = new SIZE { cx = bmp.Width, cy = bmp.Height };
                POINT ptSrc = new POINT { X = 0, Y = 0 };
                POINT ptDst = new POINT { X = left, Y = top };
                BLENDFUNCTION blend = new BLENDFUNCTION
                {
                    BlendOp = AC_SRC_OVER,
                    BlendFlags = 0,
                    SourceConstantAlpha = 255,
                    AlphaFormat = AC_SRC_ALPHA
                };
                UpdateLayeredWindow(hwnd, screenDc, ref ptDst, ref size, memDc, ref ptSrc, 0, ref blend, ULW_ALPHA);
            }
            finally
            {
                if (oldBitmap != IntPtr.Zero) SelectObject(memDc, oldBitmap);
                if (hBitmap != IntPtr.Zero) DeleteObject(hBitmap);
                if (memDc != IntPtr.Zero) DeleteDC(memDc);
                if (screenDc != IntPtr.Zero) ReleaseDC(IntPtr.Zero, screenDc);
            }
        }

        // --- Shell COM (strictly scoped & deterministically released via FinalReleaseComObject!) ---
        [ComImport, Guid("85CB6900-4D95-11CF-960C-0080C7F4EE85"), InterfaceType(ComInterfaceType.InterfaceIsIDispatch)]
        public interface IShellWindows
        {
            int Count { get; }
            [return: MarshalAs(UnmanagedType.IDispatch)] object Item([Optional] object index);
            [return: MarshalAs(UnmanagedType.IUnknown)] object _NewEnum();
            void Register([MarshalAs(UnmanagedType.IDispatch)] object pid, int hwnd, int swClass, out int plCookie);
            void RegisterPending(int lThreadId, ref object pvarloc, ref object pvarlocRoot, int swClass, out int plCookie);
            void Revoke(int lCookie);
            void OnNavigate(int lCookie, ref object pvarloc);
            void OnActivated(int lCookie, bool fActive);
            [return: MarshalAs(UnmanagedType.IDispatch)]
            object FindWindowSW(ref object pvarloc, ref object pvarlocRoot, int swClass, out int pHWND, int swfwOptions);
        }

        [ComImport, Guid("6D5140C1-7436-11CE-8034-00AA006009FA"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        public interface IServiceProvider
        {
            int QueryService(ref Guid guidService, ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out object ppvObject);
        }

        [ComImport, Guid("000214E2-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        public interface IShellBrowser
        {
            int GetWindow(out IntPtr phwnd);
            int ContextSensitiveHelp(bool fEnterMode);
            int InsertMenusSB(IntPtr hmenuShared, IntPtr lpMenuWidths);
            int SetMenuSB(IntPtr hmenuShared, IntPtr holemenuRes, IntPtr hwndActiveObject);
            int RemoveMenusSB(IntPtr hmenuShared);
            int SetStatusTextSB(IntPtr pszStatusText);
            int EnableModelessSB(bool fEnable);
            int TranslateAcceleratorSB(IntPtr pmsg, ushort wID);
            int BrowseObject(IntPtr pidl, uint wFlags);
            int GetViewStateStream(uint grfMode, out IntPtr ppStrm);
            int GetControlWindow(uint id, out IntPtr phwnd);
            int SendControlMsg(uint id, uint uMsg, IntPtr wParam, IntPtr lParam, out IntPtr pret);
            int QueryActiveShellView([MarshalAs(UnmanagedType.Interface)] out object ppshv);
        }

        [ComImport, Guid("cde725b0-ccc9-4519-917e-325d72fab4ce"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        public interface IFolderView
        {
            int GetCurrentViewMode(out uint pViewMode);
            int SetCurrentViewMode(uint ViewMode);
            int GetFolder(ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out object ppv);
            int Item(int iItemIndex, out IntPtr ppidl);
            int ItemCount(uint uFlags, out int pcItems);
            int Items(uint uFlags, ref Guid riid, [MarshalAs(UnmanagedType.Interface)] out object ppv);
            int GetSelectionMarkedItem(out int piItem);
            int GetFocusedItem(out int piItem);
            int GetItemPosition(IntPtr pidl, out POINT ppt);
            int GetSpacing(out POINT ppt);
            int GetDefaultSpacing(out POINT ppt);
            int GetAutoArrange();
            int SelectItem(int iItem, uint dwFlags);
            int SelectAndPositionItems(uint cidl, [MarshalAs(UnmanagedType.LPArray)] IntPtr[] apidl, [MarshalAs(UnmanagedType.LPArray)] POINT[] apt, uint dwFlags);
        }

        [DllImport("shell32.dll")]
        public static extern int SHGetNameFromIDList(IntPtr pidl, uint sigdnName, [MarshalAs(UnmanagedType.LPWStr)] out string ppszName);

        [DllImport("shell32.dll")]
        public static extern int SHParseDisplayName([MarshalAs(UnmanagedType.LPWStr)] string pszName, IntPtr pbc, out IntPtr ppidl, uint sfgaoIn, out uint psfgaoOut);

        [DllImport("ole32.dll")]
        public static extern void CoTaskMemFree(IntPtr pv);

        public const uint SHGFI_PIDL = 0x000000008;
        public const uint SHGFI_SYSICONINDEX = 0x000004000;
        public const int SHIL_EXTRALARGE = 0x2;
        public const int ILD_TRANSPARENT = 0x00000001;

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        public struct SHFILEINFO
        {
            public IntPtr hIcon;
            public int iIcon;
            public uint dwAttributes;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szDisplayName;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)] public string szTypeName;
        }

        [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
        public static extern IntPtr SHGetFileInfo(IntPtr pidl, uint dwFileAttributes, ref SHFILEINFO psfi, uint cbFileInfo, uint uFlags);

        [DllImport("shell32.dll", CharSet = CharSet.Unicode, EntryPoint = "SHGetFileInfoW")]
        public static extern IntPtr SHGetFileInfoByPath(string pszPath, uint dwFileAttributes, ref SHFILEINFO psfi, uint cbFileInfo, uint uFlags);

        [DllImport("shell32.dll", EntryPoint = "#727")]
        public static extern int SHGetImageList(int iImageList, ref Guid riid, out IImageList ppv);

        [ComImport, Guid("46EB5926-582E-4017-9FDF-E8998DAA0950"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        public interface IImageList
        {
            [PreserveSig] int Add(IntPtr hbmImage, IntPtr hbmMask, ref int pi);
            [PreserveSig] int ReplaceIcon(int i, IntPtr hicon, ref int pi);
            [PreserveSig] int SetOverlayImage(int iImage, int iOverlay);
            [PreserveSig] int Replace(int i, IntPtr hbmImage, IntPtr hbmMask);
            [PreserveSig] int AddMasked(IntPtr hbmImage, int crMask, ref int pi);
            [PreserveSig] int Draw(IntPtr pimldp);
            [PreserveSig] int Remove(int i);
            [PreserveSig] int GetIcon(int i, int flags, out IntPtr picon);
        }

        // Execute an action against IFolderView and IMMEDIATELY release every single COM object so Explorer never blocks!
        public static void WithDesktopFolderView(Action<IFolderView> action)
        {
            IShellWindows sw = null;
            object disp = null;
            object sbObj = null;
            object svObj = null;
            try
            {
                Type t = Type.GetTypeFromCLSID(new Guid("9BA05972-F6A8-11CF-A442-00A0C90A8F39"));
                sw = (IShellWindows)Activator.CreateInstance(t);
                object loc = 0;
                object root = new object();
                int hwnd;
                disp = sw.FindWindowSW(ref loc, ref root, 8, out hwnd, 1);
                IServiceProvider sp = disp as IServiceProvider;
                if (sp == null) return;

                Guid sidTop = new Guid("4C96BE40-915C-11CF-99D3-00AA004AE837");
                Guid iidSb = typeof(IShellBrowser).GUID;
                if (sp.QueryService(ref sidTop, ref iidSb, out sbObj) != 0 || sbObj == null) return;

                IShellBrowser sb = (IShellBrowser)sbObj;
                if (sb.QueryActiveShellView(out svObj) != 0 || svObj == null) return;

                IFolderView fv = svObj as IFolderView;
                if (fv != null) action(fv);
            }
            catch { }
            finally
            {
                SafeReleaseCom(svObj);
                SafeReleaseCom(sbObj);
                SafeReleaseCom(disp);
                SafeReleaseCom(sw);
            }
        }

        public static void SafeReleaseCom(object o)
        {
            if (o != null && Marshal.IsComObject(o))
            {
                try { Marshal.FinalReleaseComObject(o); } catch { }
            }
        }

        public static Bitmap ExtractIconBitmapOnce(IntPtr pidl, string parsePath)
        {
            try
            {
                if (!string.IsNullOrEmpty(parsePath) && parsePath.EndsWith(".url", StringComparison.OrdinalIgnoreCase) && File.Exists(parsePath))
                {
                    string[] lines = File.ReadAllLines(parsePath);
                    foreach (string line in lines)
                    {
                        if (line.StartsWith("IconFile=", StringComparison.OrdinalIgnoreCase))
                        {
                            string iconFile = line.Substring(9).Trim();
                            if (File.Exists(iconFile))
                            {
                                SHFILEINFO urlInfo = new SHFILEINFO();
                                if (SHGetFileInfoByPath(iconFile, 0, ref urlInfo, (uint)Marshal.SizeOf(urlInfo), SHGFI_SYSICONINDEX) != IntPtr.Zero)
                                {
                                    Bitmap uBmp = ExtractFromImageList(urlInfo.iIcon);
                                    if (uBmp != null) return uBmp;
                                }
                            }
                        }
                    }
                }

                SHFILEINFO shfi = new SHFILEINFO();
                if (SHGetFileInfo(pidl, 0, ref shfi, (uint)Marshal.SizeOf(shfi), SHGFI_PIDL | SHGFI_SYSICONINDEX) != IntPtr.Zero)
                {
                    Bitmap bmp = ExtractFromImageList(shfi.iIcon);
                    if (bmp != null) return bmp;
                }
            }
            catch { }
            return null;
        }

        private static Bitmap ExtractFromImageList(int iconIndex)
        {
            IImageList imgList = null;
            IntPtr hIcon = IntPtr.Zero;
            try
            {
                Guid iid = new Guid("46EB5926-582E-4017-9FDF-E8998DAA0950");
                if (SHGetImageList(SHIL_EXTRALARGE, ref iid, out imgList) == 0 && imgList != null)
                {
                    if (imgList.GetIcon(iconIndex, ILD_TRANSPARENT, out hIcon) == 0 && hIcon != IntPtr.Zero)
                    {
                        using (Icon ic = Icon.FromHandle(hIcon))
                        {
                            Bitmap copy = new Bitmap(ic.Width, ic.Height, PixelFormat.Format32bppArgb);
                            using (Graphics g = Graphics.FromImage(copy))
                            {
                                g.Clear(Color.Transparent);
                                g.DrawIcon(ic, new Rectangle(0, 0, ic.Width, ic.Height));
                            }
                            return copy;
                        }
                    }
                }
            }
            catch { }
            finally
            {
                if (hIcon != IntPtr.Zero) DestroyIcon(hIcon);
                SafeReleaseCom(imgList);
            }
            return null;
        }

        public static void ToggleClassicDesktopIcons()
        {
            IntPtr progman = FindWindow("Progman", null);
            IntPtr dv = FindWindowEx(progman, IntPtr.Zero, "SHELLDLL_DefView", null);
            if (dv == IntPtr.Zero)
            {
                EnumWindows(delegate(IntPtr h, IntPtr l)
                {
                    IntPtr x = FindWindowEx(h, IntPtr.Zero, "SHELLDLL_DefView", null);
                    if (x != IntPtr.Zero) { dv = x; return false; }
                    return true;
                }, IntPtr.Zero);
            }
            if (dv != IntPtr.Zero)
            {
                SendMessage(dv, 0x0111, new IntPtr(0x7402), IntPtr.Zero);
            }
        }
    }

    // Ultra-light 3KB top-edge bezel sensor
    public class TopEdgeSensorForm : Form
    {
        private readonly DesktopVeilForm _veil;
        private readonly System.Windows.Forms.Timer _dwellTimer;
        private Bitmap _bmpIdle;
        private Bitmap _bmpHover;

        public TopEdgeSensorForm(DesktopVeilForm veil)
        {
            _veil = veil;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = true;

            Rectangle screen = Screen.PrimaryScreen.Bounds;
            int w = 560;
            int h = 10;
            Bounds = new Rectangle((screen.Width - w) / 2, 0, w, h);

            _bmpIdle = RenderBar(w, h, Color.FromArgb(75, 248, 250, 252), 240);
            _bmpHover = RenderBar(w, h, Color.FromArgb(210, 251, 191, 36), 340);

            _dwellTimer = new System.Windows.Forms.Timer { Interval = 90 };
            _dwellTimer.Tick += delegate
            {
                _dwellTimer.Stop();
                if (Bounds.Contains(Cursor.Position) && !_veil.IsVeilOpen)
                {
                    _veil.SlideDown();
                }
            };

            MouseEnter += delegate
            {
                Win32.SetLayeredBitmap(Handle, _bmpHover, Left, Top);
                if (!_veil.IsVeilOpen) _dwellTimer.Start();
            };
            MouseLeave += delegate
            {
                _dwellTimer.Stop();
                Win32.SetLayeredBitmap(Handle, _bmpIdle, Left, Top);
            };
            MouseDown += delegate(object s, MouseEventArgs e)
            {
                if (e.Button == MouseButtons.Left)
                {
                    _dwellTimer.Stop();
                    _veil.ToggleVeil();
                }
            };
        }

        protected override CreateParams CreateParams
        {
            get
            {
                CreateParams cp = base.CreateParams;
                cp.ExStyle |= Win32.WS_EX_LAYERED | Win32.WS_EX_TOOLWINDOW | Win32.WS_EX_TOPMOST | Win32.WS_EX_NOACTIVATE;
                return cp;
            }
        }

        protected override bool ShowWithoutActivation { get { return true; } }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            Win32.SetLayeredBitmap(Handle, _bmpIdle, Left, Top);
        }

        private static Bitmap RenderBar(int w, int h, Color lineCol, int lineW)
        {
            Bitmap bmp = new Bitmap(w, h, PixelFormat.Format32bppPArgb);
            using (Graphics g = Graphics.FromImage(bmp))
            {
                // Alpha = 2 invisible hit area so mouse events register cleanly
                using (SolidBrush hit = new SolidBrush(Color.FromArgb(2, 0, 0, 0)))
                    g.FillRectangle(hit, 0, 0, w, h);
                using (SolidBrush b = new SolidBrush(lineCol))
                    g.FillRectangle(b, (w - lineW) / 2, 0, lineW, 3);
            }
            return bmp;
        }
    }

    // Custom Win32 Per-Pixel Alpha Floating Glass Context Menu (Aether Eclipse Design)
    public class AetherMenuRow
    {
        public string Kind; // "header", "seg", "slider", "swatches", "sep", "action", "toggle"
        public string Text;
        public string IconGlyph;
        public bool IsAccent;
        public bool IsDanger;
        public bool Checked;
        public Func<bool> GetChecked;
        public Action OnClick;
        public Action<bool> OnToggle;
        public Rectangle Bounds;
    }

    public class AetherContextMenuForm : Form
    {
        private readonly float _dpi;
        private readonly List<AetherMenuRow> _rows;
        private readonly Func<int> _getAlpha;
        private readonly Action<int> _setAlpha;
        private readonly Func<int> _getTint;
        private readonly Action<int> _setTint;
        private readonly Func<bool> _getGrid;
        private readonly Action<bool> _setGrid;

        private int _menuW;
        private int _menuH;
        private int _shadowPad;
        private int _hoverRow = -1;
        private int _hoverSub = -1; // 0/1 for seg, 0/1/2 for swatches
        private bool _draggingSlider = false;
        private Rectangle _sliderTrackRect;
        private Rectangle _segLeftRect;
        private Rectangle _segRightRect;
        private Rectangle[] _swatchRects = new Rectangle[3];
        private Bitmap _bmp;

        public AetherContextMenuForm(
            float dpiScale,
            List<AetherMenuRow> rows,
            Func<int> getAlpha, Action<int> setAlpha,
            Func<int> getTint, Action<int> setTint,
            Func<bool> getGrid, Action<bool> setGrid)
        {
            _dpi = dpiScale;
            _rows = rows;
            _getAlpha = getAlpha;
            _setAlpha = setAlpha;
            _getTint = getTint;
            _setTint = setTint;
            _getGrid = getGrid;
            _setGrid = setGrid;

            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = true;

            _shadowPad = S(12);
            _menuW = S(286);
            LayoutRows();

            MouseMove += OnMenuMouseMove;
            MouseDown += OnMenuMouseDown;
            MouseUp += OnMenuMouseUp;
            MouseLeave += delegate
            {
                if (!_draggingSlider && (_hoverRow != -1 || _hoverSub != -1))
                {
                    _hoverRow = -1;
                    _hoverSub = -1;
                    RenderMenu();
                }
            };
            KeyDown += delegate(object s, KeyEventArgs e)
            {
                if (e.KeyCode == Keys.Escape) Close();
            };
            Deactivate += delegate { Close(); };
        }

        private int S(float v) { return (int)Math.Round(v * _dpi); }

        protected override CreateParams CreateParams
        {
            get
            {
                CreateParams cp = base.CreateParams;
                cp.ExStyle |= Win32.WS_EX_LAYERED | Win32.WS_EX_TOOLWINDOW | Win32.WS_EX_TOPMOST;
                return cp;
            }
        }

        private void LayoutRows()
        {
            int padX = S(10);
            int y = _shadowPad + S(10);
            int innerW = _menuW - padX * 2;

            for (int i = 0; i < _rows.Count; i++)
            {
                AetherMenuRow r = _rows[i];
                int h;
                if (r.Kind == "header") h = S(26);
                else if (r.Kind == "seg") h = S(38);
                else if (r.Kind == "slider") h = S(54);
                else if (r.Kind == "swatches") h = S(36);
                else if (r.Kind == "sep") h = S(11);
                else h = S(34);

                r.Bounds = new Rectangle(_shadowPad + padX, y, innerW, h);
                y += h;
            }

            _menuH = (y - _shadowPad) + S(10);
            Size = new Size(_menuW + _shadowPad * 2, _menuH + _shadowPad * 2);
        }

        public void ShowAt(Point screenPt)
        {
            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            int totalW = _menuW + _shadowPad * 2;
            int totalH = _menuH + _shadowPad * 2;

            int x = screenPt.X - _shadowPad;
            int y = screenPt.Y - _shadowPad;
            if (x + _menuW + _shadowPad > wa.Right - S(8)) x = screenPt.X - _menuW - _shadowPad;
            if (y + _menuH + _shadowPad > wa.Bottom - S(8)) y = screenPt.Y - _menuH - _shadowPad;
            if (x < wa.Left - _shadowPad + S(8)) x = wa.Left - _shadowPad + S(8);
            if (y < wa.Top - _shadowPad + S(8)) y = wa.Top - _shadowPad + S(8);

            Bounds = new Rectangle(x, y, totalW, totalH);
            Show();
            RenderMenu();
            Win32.SetForegroundWindow(Handle);
            Focus();
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            if (_bmp != null) { _bmp.Dispose(); _bmp = null; }
            base.OnFormClosed(e);
        }

        private void RenderMenu()
        {
            if (!IsHandleCreated) return;
            int w = Width;
            int h = Height;
            if (_bmp == null || _bmp.Width != w || _bmp.Height != h)
            {
                if (_bmp != null) _bmp.Dispose();
                _bmp = new Bitmap(w, h, PixelFormat.Format32bppPArgb);
            }

            using (Graphics g = Graphics.FromImage(_bmp))
            {
                g.CompositingMode = CompositingMode.SourceCopy;
                g.Clear(Color.Transparent);
                g.CompositingMode = CompositingMode.SourceOver;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;

                Rectangle card = new Rectangle(_shadowPad, _shadowPad, _menuW, _menuH);
                int rad = S(13);

                // Soft multi-layer ambient shadow
                for (int i = 4; i >= 1; i--)
                {
                    int spread = S(i * 2.2f);
                    Rectangle sr = new Rectangle(card.X - spread / 2, card.Y + S(i * 1.1f), card.Width + spread, card.Height + spread / 2);
                    using (GraphicsPath sp = MakeRoundRect(sr, rad + spread / 2))
                    using (SolidBrush sb = new SolidBrush(Color.FromArgb(24, 3, 2, 10)))
                        g.FillPath(sb, sp);
                }

                // Deep Aether Eclipse glass panel background
                using (GraphicsPath cardPath = MakeRoundRect(card, rad))
                {
                    using (LinearGradientBrush bg = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.X, card.Bottom),
                        Color.FromArgb(242, 18, 14, 30), Color.FromArgb(246, 11, 9, 19)))
                    {
                        g.FillPath(bg, cardPath);
                    }

                    // Subtle top-left amber-violet specular sheen
                    using (LinearGradientBrush sheen = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.Right, card.Y + S(56)),
                        Color.FromArgb(22, 245, 169, 66), Color.FromArgb(0, 180, 142, 242)))
                    {
                        g.FillPath(sheen, cardPath);
                    }

                    // Crisp hairline glass border
                    using (Pen borderPen = new Pen(Color.FromArgb(52, 210, 195, 255), 1.2f))
                        g.DrawPath(borderPen, cardPath);
                }

                using (Font fMain = new Font("Segoe UI", 9.0f, FontStyle.Regular))
                using (Font fBold = new Font("Segoe UI Semibold", 9.0f, FontStyle.Regular))
                using (Font fSmall = new Font("Segoe UI Semibold", 8.0f, FontStyle.Regular))
                using (Font fGlyph = new Font("Segoe UI Symbol", 9.5f, FontStyle.Regular))
                using (StringFormat sfLeft = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center, Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap })
                using (StringFormat sfCenter = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center, FormatFlags = StringFormatFlags.NoWrap })
                using (StringFormat sfRight = new StringFormat { Alignment = StringAlignment.Far, LineAlignment = StringAlignment.Center, FormatFlags = StringFormatFlags.NoWrap })
                {
                    for (int i = 0; i < _rows.Count; i++)
                    {
                        AetherMenuRow r = _rows[i];
                        bool isHov = (i == _hoverRow);

                        if (r.Kind == "header")
                        {
                            using (SolidBrush hb = new SolidBrush(Color.FromArgb(150, 184, 174, 212)))
                                g.DrawString(r.Text, fSmall, hb, new RectangleF(r.Bounds.X + S(10), r.Bounds.Y, r.Bounds.Width - S(20), r.Bounds.Height), sfLeft);
                        }
                        else if (r.Kind == "sep")
                        {
                            int ly = r.Bounds.Y + r.Bounds.Height / 2;
                            using (Pen sp = new Pen(Color.FromArgb(30, 210, 195, 255), 1.0f))
                                g.DrawLine(sp, r.Bounds.X + S(6), ly, r.Bounds.Right - S(6), ly);
                        }
                        else if (r.Kind == "seg")
                        {
                            bool isGrid = (_getGrid != null) ? _getGrid() : true;
                            Rectangle pillBg = new Rectangle(r.Bounds.X + S(4), r.Bounds.Y + S(3), r.Bounds.Width - S(8), r.Bounds.Height - S(6));
                            using (GraphicsPath pp = MakeRoundRect(pillBg, S(9)))
                            using (SolidBrush pb = new SolidBrush(Color.FromArgb(200, 9, 7, 16)))
                            using (Pen pPen = new Pen(Color.FromArgb(32, 210, 195, 255), 1.0f))
                            {
                                g.FillPath(pb, pp);
                                g.DrawPath(pPen, pp);
                            }

                            int halfW = (pillBg.Width - S(6)) / 2;
                            _segLeftRect = new Rectangle(pillBg.X + S(3), pillBg.Y + S(3), halfW, pillBg.Height - S(6));
                            _segRightRect = new Rectangle(_segLeftRect.Right, pillBg.Y + S(3), pillBg.Width - S(6) - halfW, pillBg.Height - S(6));

                            DrawSegTab(g, _segLeftRect, "▦  Сітка", isGrid, isHov && _hoverSub == 0, fBold, sfCenter);
                            DrawSegTab(g, _segRightRect, "✦  Вільно", !isGrid, isHov && _hoverSub == 1, fBold, sfCenter);
                        }
                        else if (r.Kind == "slider")
                        {
                            int curAlpha = (_getAlpha != null) ? _getAlpha() : 135;
                            int pct = Math.Max(0, Math.Min(100, (int)Math.Round((1.0 - (curAlpha / 245.0)) * 100.0)));

                            RectangleF lblR = new RectangleF(r.Bounds.X + S(10), r.Bounds.Y + S(4), r.Bounds.Width - S(72), S(20));
                            using (SolidBrush tb = new SolidBrush(Color.FromArgb(228, 224, 240)))
                                g.DrawString("Прозорість фону", fBold, tb, lblR, sfLeft);

                            // Value pill badge
                            Rectangle badgeR = new Rectangle(r.Bounds.Right - S(52), r.Bounds.Y + S(5), S(42), S(19));
                            using (GraphicsPath bp = MakeRoundRect(badgeR, S(6)))
                            using (SolidBrush bb = new SolidBrush(Color.FromArgb(38, 245, 169, 66)))
                            using (SolidBrush bt = new SolidBrush(Color.FromArgb(245, 185, 88)))
                            {
                                g.FillPath(bb, bp);
                                g.DrawString(pct + "%", fSmall, bt, badgeR, sfCenter);
                            }

                            // Track
                            int trackY = r.Bounds.Y + S(34);
                            int trackH = S(6);
                            _sliderTrackRect = new Rectangle(r.Bounds.X + S(12), trackY, r.Bounds.Width - S(24), trackH);
                            using (GraphicsPath tp = MakeRoundRect(_sliderTrackRect, trackH / 2))
                            using (SolidBrush tb = new SolidBrush(Color.FromArgb(50, 210, 195, 255)))
                                g.FillPath(tb, tp);

                            int fillW = Math.Max(trackH, (int)Math.Round(_sliderTrackRect.Width * (pct / 100.0)));
                            Rectangle fillR = new Rectangle(_sliderTrackRect.X, _sliderTrackRect.Y, fillW, trackH);
                            using (GraphicsPath fp = MakeRoundRect(fillR, trackH / 2))
                            using (LinearGradientBrush fb = new LinearGradientBrush(
                                new Point(_sliderTrackRect.X, trackY), new Point(_sliderTrackRect.Right, trackY),
                                Color.FromArgb(180, 142, 242), Color.FromArgb(245, 169, 66)))
                            {
                                g.FillPath(fb, fp);
                            }

                            // Glowing circular thumb
                            int thumbD = S(14);
                            int thumbX = _sliderTrackRect.X + (int)Math.Round((_sliderTrackRect.Width - thumbD) * (pct / 100.0));
                            int thumbY = trackY + (trackH - thumbD) / 2;
                            Rectangle thumbR = new Rectangle(thumbX, thumbY, thumbD, thumbD);
                            using (SolidBrush glow = new SolidBrush(Color.FromArgb(70, 245, 169, 66)))
                                g.FillEllipse(glow, thumbR.X - S(3), thumbR.Y - S(3), thumbR.Width + S(6), thumbR.Height + S(6));
                            using (SolidBrush th = new SolidBrush(Color.FromArgb(255, 245, 224)))
                            using (Pen thPen = new Pen(Color.FromArgb(245, 169, 66), S(1.8f)))
                            {
                                g.FillEllipse(th, thumbR);
                                g.DrawEllipse(thPen, thumbR);
                            }
                        }
                        else if (r.Kind == "swatches")
                        {
                            int curTint = (_getTint != null) ? _getTint() : 0;
                            using (SolidBrush tb = new SolidBrush(Color.FromArgb(215, 210, 232)))
                                g.DrawString("Відтінок скла", fMain, tb, new RectangleF(r.Bounds.X + S(10), r.Bounds.Y, S(120), r.Bounds.Height), sfLeft);

                            int[] tids = new int[] { 0, 2, 3 };
                            Color[] cols = new Color[]
                            {
                                Color.FromArgb(255, 34, 38, 56),
                                Color.FromArgb(255, 128, 72, 118),
                                Color.FromArgb(255, 28, 86, 132)
                            };
                            int dotD = S(20);
                            int gap = S(10);
                            int startX = r.Bounds.Right - S(10) - (dotD * 3 + gap * 2);
                            int dotY = r.Bounds.Y + (r.Bounds.Height - dotD) / 2;

                            for (int k = 0; k < 3; k++)
                            {
                                Rectangle dr = new Rectangle(startX + k * (dotD + gap), dotY, dotD, dotD);
                                _swatchRects[k] = new Rectangle(dr.X - S(3), dr.Y - S(3), dr.Width + S(6), dr.Height + S(6));
                                bool active = (curTint == tids[k]);
                                bool subHov = (isHov && _hoverSub == k);

                                using (SolidBrush cb = new SolidBrush(cols[k]))
                                    g.FillEllipse(cb, dr);
                                if (active)
                                {
                                    using (Pen ap = new Pen(Color.FromArgb(245, 169, 66), S(2.0f)))
                                        g.DrawEllipse(ap, dr.X - S(2), dr.Y - S(2), dr.Width + S(4), dr.Height + S(4));
                                }
                                else if (subHov)
                                {
                                    using (Pen hp = new Pen(Color.FromArgb(140, 255, 255, 255), S(1.4f)))
                                        g.DrawEllipse(hp, dr.X - S(1), dr.Y - S(1), dr.Width + S(2), dr.Height + S(2));
                                }
                                else
                                {
                                    using (Pen bp = new Pen(Color.FromArgb(65, 255, 255, 255), 1.0f))
                                        g.DrawEllipse(bp, dr);
                                }
                            }
                        }
                        else if (r.Kind == "toggle" || r.Kind == "action")
                        {
                            if (isHov)
                            {
                                Color hovCol = r.IsDanger
                                    ? Color.FromArgb(46, 244, 63, 94)
                                    : (r.IsAccent ? Color.FromArgb(38, 245, 169, 66) : Color.FromArgb(30, 210, 195, 255));
                                using (GraphicsPath hp = MakeRoundRect(r.Bounds, S(8)))
                                using (SolidBrush hb = new SolidBrush(hovCol))
                                    g.FillPath(hb, hp);
                            }

                            int textLeft = r.Bounds.X + S(10);
                            if (!string.IsNullOrEmpty(r.IconGlyph))
                            {
                                Color glyphCol = r.IsDanger
                                    ? Color.FromArgb(251, 113, 133)
                                    : (r.IsAccent ? Color.FromArgb(245, 169, 66) : Color.FromArgb(180, 162, 224));
                                using (SolidBrush gb = new SolidBrush(glyphCol))
                                    g.DrawString(r.IconGlyph, fGlyph, gb, new RectangleF(r.Bounds.X + S(8), r.Bounds.Y, S(22), r.Bounds.Height), sfCenter);
                                textLeft = r.Bounds.X + S(33);
                            }

                            Color txtCol = r.IsDanger
                                ? (isHov ? Color.FromArgb(255, 164, 178) : Color.FromArgb(244, 128, 146))
                                : (r.IsAccent ? Color.FromArgb(250, 215, 150) : Color.FromArgb(234, 230, 245));

                            int rightPad = (r.Kind == "toggle") ? S(48) : S(10);
                            using (SolidBrush tb = new SolidBrush(txtCol))
                                g.DrawString(r.Text, r.IsAccent ? fBold : fMain, tb,
                                    new RectangleF(textLeft, r.Bounds.Y, r.Bounds.Right - textLeft - rightPad, r.Bounds.Height), sfLeft);

                            if (r.Kind == "toggle")
                            {
                                bool on = (r.GetChecked != null) ? r.GetChecked() : r.Checked;
                                int swW = S(32);
                                int swH = S(18);
                                Rectangle swR = new Rectangle(r.Bounds.Right - S(10) - swW, r.Bounds.Y + (r.Bounds.Height - swH) / 2, swW, swH);
                                using (GraphicsPath sp = MakeRoundRect(swR, swH / 2))
                                using (SolidBrush sb = new SolidBrush(on ? Color.FromArgb(235, 245, 169, 66) : Color.FromArgb(46, 210, 195, 255)))
                                    g.FillPath(sb, sp);

                                int knD = swH - S(4);
                                int knX = on ? (swR.Right - knD - S(2)) : (swR.X + S(2));
                                using (SolidBrush kb = new SolidBrush(on ? Color.FromArgb(16, 12, 26) : Color.FromArgb(220, 215, 235)))
                                    g.FillEllipse(kb, knX, swR.Y + S(2), knD, knD);
                            }
                        }
                    }
                }
            }

            Win32.SetLayeredBitmap(Handle, _bmp, Left, Top);
        }

        private void DrawSegTab(Graphics g, Rectangle rect, string label, bool active, bool hov, Font f, StringFormat sf)
        {
            if (active)
            {
                using (GraphicsPath gp = MakeRoundRect(rect, S(7)))
                using (LinearGradientBrush gb = new LinearGradientBrush(
                    new Point(rect.X, rect.Y), new Point(rect.Right, rect.Bottom),
                    Color.FromArgb(62, 245, 169, 66), Color.FromArgb(44, 180, 142, 242)))
                using (Pen gpPen = new Pen(Color.FromArgb(115, 245, 169, 66), 1.0f))
                {
                    g.FillPath(gb, gp);
                    g.DrawPath(gpPen, gp);
                }
            }
            else if (hov)
            {
                using (GraphicsPath gp = MakeRoundRect(rect, S(7)))
                using (SolidBrush hb = new SolidBrush(Color.FromArgb(22, 255, 255, 255)))
                    g.FillPath(hb, gp);
            }
            using (SolidBrush tb = new SolidBrush(active ? Color.FromArgb(255, 240, 205) : Color.FromArgb(158, 150, 182)))
                g.DrawString(label, f, tb, rect, sf);
        }

        private void UpdateSliderFromMouseX(int mx)
        {
            if (_sliderTrackRect.Width <= 0 || _setAlpha == null) return;
            double ratio = (double)(mx - _sliderTrackRect.X) / _sliderTrackRect.Width;
            ratio = Math.Max(0.0, Math.Min(1.0, ratio));
            int pct = (int)Math.Round(ratio * 100.0);
            int alpha = Math.Max(2, Math.Min(245, (int)Math.Round(245.0 * (1.0 - (pct / 100.0)))));
            _setAlpha(alpha);
            RenderMenu();
        }

        private void OnMenuMouseMove(object sender, MouseEventArgs e)
        {
            if (_draggingSlider)
            {
                UpdateSliderFromMouseX(e.X);
                return;
            }

            int foundRow = -1;
            int foundSub = -1;
            for (int i = 0; i < _rows.Count; i++)
            {
                if (_rows[i].Bounds.Contains(e.Location))
                {
                    foundRow = i;
                    if (_rows[i].Kind == "seg")
                    {
                        if (_segLeftRect.Contains(e.Location)) foundSub = 0;
                        else if (_segRightRect.Contains(e.Location)) foundSub = 1;
                    }
                    else if (_rows[i].Kind == "swatches")
                    {
                        for (int k = 0; k < 3; k++)
                            if (_swatchRects[k].Contains(e.Location)) { foundSub = k; break; }
                    }
                    break;
                }
            }

            if (foundRow != _hoverRow || foundSub != _hoverSub)
            {
                _hoverRow = foundRow;
                _hoverSub = foundSub;
                RenderMenu();
            }
        }

        private void OnMenuMouseDown(object sender, MouseEventArgs e)
        {
            if (e.Button != MouseButtons.Left) return;

            for (int i = 0; i < _rows.Count; i++)
            {
                AetherMenuRow r = _rows[i];
                if (!r.Bounds.Contains(e.Location)) continue;

                if (r.Kind == "slider")
                {
                    _draggingSlider = true;
                    Capture = true;
                    UpdateSliderFromMouseX(e.X);
                    return;
                }
                if (r.Kind == "seg")
                {
                    if (_segLeftRect.Contains(e.Location) && _setGrid != null) { _setGrid(true); RenderMenu(); }
                    else if (_segRightRect.Contains(e.Location) && _setGrid != null) { _setGrid(false); RenderMenu(); }
                    return;
                }
                if (r.Kind == "swatches")
                {
                    int[] tids = new int[] { 0, 2, 3 };
                    for (int k = 0; k < 3; k++)
                    {
                        if (_swatchRects[k].Contains(e.Location) && _setTint != null)
                        {
                            _setTint(tids[k]);
                            RenderMenu();
                            return;
                        }
                    }
                    return;
                }
                if (r.Kind == "toggle")
                {
                    bool cur = (r.GetChecked != null) ? r.GetChecked() : r.Checked;
                    if (r.OnToggle != null) r.OnToggle(!cur);
                    RenderMenu();
                    return;
                }
                if (r.Kind == "action")
                {
                    Action act = r.OnClick;
                    Close();
                    if (act != null) act();
                    return;
                }
            }
        }

        private void OnMenuMouseUp(object sender, MouseEventArgs e)
        {
            if (_draggingSlider)
            {
                _draggingSlider = false;
                Capture = false;
            }
        }

        private static GraphicsPath MakeRoundRect(Rectangle r, int radius)
        {
            GraphicsPath p = new GraphicsPath();
            int d = Math.Max(2, radius * 2);
            if (d > r.Width) d = r.Width;
            if (d > r.Height) d = r.Height;
            p.AddArc(r.X, r.Y, d, d, 180, 90);
            p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            p.CloseFigure();
            return p;
        }
    }

    // Main Ultra-Lean Win32 Per-Pixel Alpha Translucent Desktop Veil (~20 MB RAM, 0 WPF, 0 GPU idle!)
    public class DesktopVeilForm : Form
    {
        private const int HOTKEY_ID = 9002;
        private const string RUN_REG_KEY = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string RUN_VALUE_NAME = "AetherDesktop2";

        private readonly uint _toggleMsg;
        private readonly string _baseDir;
        private readonly string _cfgPath;
        private readonly string _baselinePath;
        private readonly string _layoutCachePath;
        private readonly string _iconCacheDir;

        private VeilConfig _cfg;
        private TopEdgeSensorForm _sensor;
        private AetherContextMenuForm _activeMenu;
        private SpatialDesktopItem _contextItem;

        private int _gridOriginX = 44;
        private int _gridOriginY = 3;
        private int _gridStepX = 150;
        private int _gridStepY = 164;
        private int _gridCols = 19;
        private int _gridRows = 9;

        private int _screenW;
        private int _screenH;
        private float _dpiScale = 2.0f;

        private bool _isOpen = false;
        private bool _isAnimating = false;
        private bool _animOpening = false;
        private bool _menuOpen = false;
        private Stopwatch _animClock;
        private System.Windows.Forms.Timer _animTimer;

        private Bitmap _backBuffer;
        private readonly List<SpatialDesktopItem> _items = new List<SpatialDesktopItem>();
        private SpatialDesktopItem _hoverItem = null;
        private SpatialDesktopItem _selectedItem = null;

        // Dragging state
        private SpatialDesktopItem _dragItem = null;
        private bool _isDragging = false;
        private Point _dragStartMouse;
        private int _dragOrigX;
        private int _dragOrigY;
        private int _dragCurX;
        private int _dragCurY;

        // Type-to-find & HUD Toast (strictly separated so toasts NEVER dim icons!)
        private string _typeBuffer = "";
        private System.Windows.Forms.Timer _typeResetTimer;
        private string _toastText = "";
        private System.Windows.Forms.Timer _toastTimer;

        // Background quiet file watchers (ONLY FileName | DirectoryName, never LastWrite!)
        private FileSystemWatcher _fswUser;
        private FileSystemWatcher _fswPub;
        private System.Windows.Forms.Timer _fswDebounce;

        // Zero-CPU WinEvent hooks to auto-hide top sensor bar whenever app windows are open
        private Win32.WinEventDelegate _winEventProc;
        private IntPtr _hookForeground = IntPtr.Zero;
        private IntPtr _hookMinMax = IntPtr.Zero;
        private IntPtr _hookObjShowHide = IntPtr.Zero;
        private IntPtr _hookCloak = IntPtr.Zero;
        private System.Windows.Forms.Timer _sensorVisDebounce;

        public bool IsVeilOpen { get { return _isOpen; } }

        public DesktopVeilForm(uint toggleMsg)
        {
            _toggleMsg = toggleMsg;
            _baseDir = AppDomain.CurrentDomain.BaseDirectory;
            _cfgPath = Path.Combine(_baseDir, "veil_config.json");
            _baselinePath = Path.Combine(_baseDir, "baseline_positions.json");
            _layoutCachePath = Path.Combine(_baseDir, "layout_cache.json");
            _iconCacheDir = Path.Combine(_baseDir, "icon_cache");
            Directory.CreateDirectory(_iconCacheDir);

            LoadConfig();

            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = true;
            Text = "Aether Translucent Desktop";
            AllowDrop = true;

            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            _screenW = wa.Width;
            _screenH = wa.Height;
            using (Graphics g = Graphics.FromHwnd(IntPtr.Zero))
            {
                _dpiScale = g.DpiX / 96.0f;
            }
            Bounds = new Rectangle(0, -_screenH - 20, _screenW, _screenH);

            _animTimer = new System.Windows.Forms.Timer { Interval = 7 }; // ~144Hz smooth DWM SetWindowPos ticks
            _animTimer.Tick += OnAnimTick;

            _typeResetTimer = new System.Windows.Forms.Timer { Interval = 2400 };
            _typeResetTimer.Tick += delegate
            {
                _typeResetTimer.Stop();
                if (!string.IsNullOrEmpty(_typeBuffer))
                {
                    _typeBuffer = "";
                    _selectedItem = null;
                    if (_isOpen) RedrawLayeredSurface(0);
                }
            };

            _toastTimer = new System.Windows.Forms.Timer { Interval = 1500 };
            _toastTimer.Tick += delegate
            {
                _toastTimer.Stop();
                if (!string.IsNullOrEmpty(_toastText))
                {
                    _toastText = "";
                    if (_isOpen) RedrawLayeredSurface(0);
                }
            };

            // 1. FAST DISK CACHE LOAD (~12ms, ZERO Explorer COM calls, ZERO .exe touches, ZERO Malwarebytes scans at boot!)
            bool loadedFromCache = TryLoadFromLocalDiskCache();
            if (!loadedFromCache)
            {
                SyncWithExplorerAndSaveCache();
            }

            if (!File.Exists(_baselinePath) && _items.Count > 0)
            {
                SaveCurrentAsBaseline();
            }

            // 2. Schedule a quiet delayed background check 8 seconds after startup so Windows login is 100% uncontended
            System.Windows.Forms.Timer delayedBootCheck = new System.Windows.Forms.Timer { Interval = 8000 };
            delayedBootCheck.Tick += delegate
            {
                delayedBootCheck.Stop();
                delayedBootCheck.Dispose();
                if (!_isOpen && _dragItem == null)
                {
                    CheckIfDesktopCountChangedQuietly();
                }
            };
            delayedBootCheck.Start();

            SetupFileWatchers();

            MouseMove += OnVeilMouseMove;
            MouseDown += OnVeilMouseDown;
            MouseUp += OnVeilMouseUp;
            MouseDoubleClick += OnVeilMouseDoubleClick;
            MouseWheel += OnVeilMouseWheel;
            KeyDown += OnVeilKeyDown;
            KeyPress += OnVeilKeyPress;
            DragEnter += delegate(object s, DragEventArgs e)
            {
                e.Effect = e.Data.GetDataPresent(DataFormats.FileDrop) ? DragDropEffects.Copy : DragDropEffects.None;
            };
            DragDrop += OnFilesDropped;
        }

        protected override CreateParams CreateParams
        {
            get
            {
                CreateParams cp = base.CreateParams;
                cp.ExStyle |= Win32.WS_EX_LAYERED | Win32.WS_EX_TOOLWINDOW | Win32.WS_EX_TOPMOST;
                return cp;
            }
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Win32.RegisterHotKey(Handle, HOTKEY_ID, Win32.MOD_ALT, Win32.VK_OEM_3);
        }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            // Hide immediately after handle init so 0 MB DWM surface stays active while closed!
            Win32.ShowWindow(Handle, 0 /* SW_HIDE */);
            _sensor = new TopEdgeSensorForm(this);
            _sensor.Show();
            SetupDesktopVisibilityHooks();
            UpdateSensorVisibilityNow();
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            if (IsHandleCreated) Win32.UnregisterHotKey(Handle, HOTKEY_ID);
            UnhookDesktopVisibilityHooks();
            if (_fswUser != null) _fswUser.Dispose();
            if (_fswPub != null) _fswPub.Dispose();
            if (_backBuffer != null) { _backBuffer.Dispose(); _backBuffer = null; }
            ClearItems();
            if (_sensor != null) _sensor.Close();
            base.OnFormClosed(e);
        }

        private void SetupDesktopVisibilityHooks()
        {
            _sensorVisDebounce = new System.Windows.Forms.Timer { Interval = 65 };
            _sensorVisDebounce.Tick += delegate
            {
                _sensorVisDebounce.Stop();
                UpdateSensorVisibilityNow();
            };

            _winEventProc = new Win32.WinEventDelegate(OnSystemWinEvent);
            uint flags = Win32.WINEVENT_OUTOFCONTEXT | Win32.WINEVENT_SKIPOWNPROCESS;
            // EVENT_SYSTEM_FOREGROUND (0x0003)
            _hookForeground = Win32.SetWinEventHook(0x0003, 0x0003, IntPtr.Zero, _winEventProc, 0, 0, flags);
            // EVENT_SYSTEM_MINIMIZESTART..END (0x0016..0x0017)
            _hookMinMax = Win32.SetWinEventHook(0x0016, 0x0017, IntPtr.Zero, _winEventProc, 0, 0, flags);
            // EVENT_OBJECT_CREATE..HIDE & LOCATIONCHANGE (0x8000..0x800B — filtered fast to top-level windows only!)
            _hookObjShowHide = Win32.SetWinEventHook(0x8002, 0x8003, IntPtr.Zero, _winEventProc, 0, 0, flags);
            // EVENT_OBJECT_CLOAKED..UNCLOAKED (0x8017..0x8018)
            _hookCloak = Win32.SetWinEventHook(0x8017, 0x8018, IntPtr.Zero, _winEventProc, 0, 0, flags);
        }

        private void UnhookDesktopVisibilityHooks()
        {
            if (_hookForeground != IntPtr.Zero) { Win32.UnhookWinEvent(_hookForeground); _hookForeground = IntPtr.Zero; }
            if (_hookMinMax != IntPtr.Zero) { Win32.UnhookWinEvent(_hookMinMax); _hookMinMax = IntPtr.Zero; }
            if (_hookObjShowHide != IntPtr.Zero) { Win32.UnhookWinEvent(_hookObjShowHide); _hookObjShowHide = IntPtr.Zero; }
            if (_hookCloak != IntPtr.Zero) { Win32.UnhookWinEvent(_hookCloak); _hookCloak = IntPtr.Zero; }
        }

        private void OnSystemWinEvent(IntPtr hWinEventHook, uint eventType, IntPtr hwnd, int idObject, int idChild, uint dwEventThread, uint dwmsEventTime)
        {
            // Ignore child control events; only care about top-level window show/hide/minimize/foreground
            if (idObject != 0 || hwnd == IntPtr.Zero) return;
            if (_sensorVisDebounce != null)
            {
                _sensorVisDebounce.Stop();
                _sensorVisDebounce.Start();
            }
        }

        public void UpdateSensorVisibilityNow()
        {
            if (_sensor == null || !_sensor.IsHandleCreated) return;
            if (!_cfg.TopEdgeTriggerEnabled)
            {
                Win32.ShowWindow(_sensor.Handle, 0 /* SW_HIDE */);
                return;
            }
            bool onCleanDesktop = Win32.IsCleanDesktopVisible(Handle, _sensor.Handle, _screenW, _screenH);
            Win32.ShowWindow(_sensor.Handle, onCleanDesktop ? 4 /* SW_SHOWNOACTIVATE */ : 0 /* SW_HIDE */);
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == Win32.WM_HOTKEY && m.WParam.ToInt64() == HOTKEY_ID)
            {
                ToggleVeil();
                return;
            }
            if (_toggleMsg != 0 && (uint)m.Msg == _toggleMsg)
            {
                ToggleVeil();
                return;
            }
            if (m.Msg == Win32.WM_ACTIVATE && ((int)m.WParam & 0xFFFF) == Win32.WA_INACTIVE)
            {
                if (_isOpen && !_isAnimating && !_menuOpen)
                {
                    SlideUp();
                }
            }
            base.WndProc(ref m);
        }

        // --- Config ---
        private void LoadConfig()
        {
            try
            {
                if (File.Exists(_cfgPath))
                {
                    JavaScriptSerializer ser = new JavaScriptSerializer();
                    VeilConfig c = ser.Deserialize<VeilConfig>(File.ReadAllText(_cfgPath));
                    if (c != null)
                    {
                        if (c.BackdropAlpha <= 0) c.BackdropAlpha = 135;
                        c.BackdropAlpha = Math.Max(2, Math.Min(245, c.BackdropAlpha));
                        _cfg = c;
                        return;
                    }
                }
            }
            catch { }
            _cfg = new VeilConfig();
        }

        private void SaveConfig()
        {
            try
            {
                JavaScriptSerializer ser = new JavaScriptSerializer();
                File.WriteAllText(_cfgPath, ser.Serialize(_cfg));
            }
            catch { }
        }

        // --- Fast Local Disk Cache (Zero Boot Scan!) ---
        private static string ComputeIconHash(string key)
        {
            using (MD5 md5 = MD5.Create())
            {
                byte[] b = md5.ComputeHash(Encoding.UTF8.GetBytes(key.ToLowerInvariant()));
                StringBuilder sb = new StringBuilder(32);
                for (int i = 0; i < b.Length; i++) sb.Append(b[i].ToString("x2"));
                return sb.ToString() + ".png";
            }
        }

        private bool TryLoadFromLocalDiskCache()
        {
            try
            {
                if (!File.Exists(_layoutCachePath)) return false;
                JavaScriptSerializer ser = new JavaScriptSerializer();
                CachedLayoutFile cache = ser.Deserialize<CachedLayoutFile>(File.ReadAllText(_layoutCachePath));
                if (cache == null || cache.Items == null || cache.Items.Count == 0) return false;

                if (cache.GridStepX >= 80) _gridStepX = cache.GridStepX;
                if (cache.GridStepY >= 80) _gridStepY = cache.GridStepY;
                _gridOriginX = cache.GridOriginX;
                _gridOriginY = cache.GridOriginY;
                RecalcGridBounds();

                ClearItems();
                foreach (CachedLayoutItem ci in cache.Items)
                {
                    Bitmap bmp = null;
                    if (!string.IsNullOrEmpty(ci.IconPngName))
                    {
                        string pngPath = Path.Combine(_iconCacheDir, ci.IconPngName);
                        if (File.Exists(pngPath))
                        {
                            using (FileStream fs = new FileStream(pngPath, FileMode.Open, FileAccess.Read, FileShare.Read))
                            {
                                bmp = new Bitmap(fs);
                            }
                        }
                    }
                    SpatialDesktopItem item = new SpatialDesktopItem
                    {
                        Key = ci.Key,
                        DisplayName = ci.DisplayName,
                        ParsingPath = ci.ParsingPath,
                        PhysX = ci.PhysX,
                        PhysY = ci.PhysY,
                        IconPngName = ci.IconPngName,
                        IconBitmap = bmp
                    };
                    UpdateHitRect(item);
                    _items.Add(item);
                }
                return _items.Count > 0;
            }
            catch { return false; }
        }

        private void SaveLocalDiskCache()
        {
            try
            {
                CachedLayoutFile cache = new CachedLayoutFile
                {
                    GridOriginX = _gridOriginX,
                    GridOriginY = _gridOriginY,
                    GridStepX = _gridStepX,
                    GridStepY = _gridStepY,
                    Items = new List<CachedLayoutItem>()
                };
                foreach (SpatialDesktopItem it in _items)
                {
                    cache.Items.Add(new CachedLayoutItem
                    {
                        Key = it.Key,
                        DisplayName = it.DisplayName,
                        ParsingPath = it.ParsingPath,
                        PhysX = it.PhysX,
                        PhysY = it.PhysY,
                        IconPngName = it.IconPngName
                    });
                }
                JavaScriptSerializer ser = new JavaScriptSerializer();
                File.WriteAllText(_layoutCachePath, ser.Serialize(cache));
            }
            catch { }
        }

        private void SyncWithExplorerAndSaveCache()
        {
            // Reuse existing in-memory or on-disk cached PNGs so we ONLY touch .exe files for BRAND NEW shortcuts!
            Dictionary<string, Bitmap> prevIcons = new Dictionary<string, Bitmap>(StringComparer.OrdinalIgnoreCase);
            foreach (SpatialDesktopItem old in _items)
            {
                if (old.IconBitmap != null && !prevIcons.ContainsKey(old.Key))
                {
                    prevIcons[old.Key] = old.IconBitmap;
                    old.IconBitmap = null;
                }
            }
            ClearItems();

            int minX = int.MaxValue;
            int minY = int.MaxValue;

            Win32.WithDesktopFolderView(delegate(Win32.IFolderView fv)
            {
                Win32.POINT sp;
                if (fv.GetSpacing(out sp) == 0 && sp.X >= 80 && sp.Y >= 80)
                {
                    _gridStepX = sp.X;
                    _gridStepY = sp.Y;
                }

                int count;
                if (fv.ItemCount(0, out count) != 0 || count <= 0) return;

                for (int i = 0; i < count; i++)
                {
                    IntPtr pidl;
                    if (fv.Item(i, out pidl) != 0 || pidl == IntPtr.Zero) continue;
                    try
                    {
                        Win32.POINT pt;
                        fv.GetItemPosition(pidl, out pt);
                        if (pt.X >= 0 && pt.X < minX) minX = pt.X;
                        if (pt.Y >= 0 && pt.Y < minY) minY = pt.Y;

                        string dispName = "";
                        string parsePath = "";
                        Win32.SHGetNameFromIDList(pidl, 0x00000000, out dispName);
                        Win32.SHGetNameFromIDList(pidl, 0x80028000, out parsePath);
                        if (string.IsNullOrEmpty(dispName)) dispName = Path.GetFileNameWithoutExtension(parsePath ?? "");

                        string key = !string.IsNullOrEmpty(parsePath) ? parsePath : ("virtual:" + dispName);
                        string pngName = ComputeIconHash(key);
                        string pngPath = Path.Combine(_iconCacheDir, pngName);

                        Bitmap iconBmp = null;
                        if (prevIcons.TryGetValue(key, out iconBmp))
                        {
                            prevIcons.Remove(key);
                        }
                        else if (File.Exists(pngPath))
                        {
                            try
                            {
                                using (FileStream fs = new FileStream(pngPath, FileMode.Open, FileAccess.Read, FileShare.Read))
                                    iconBmp = new Bitmap(fs);
                            }
                            catch { }
                        }

                        if (iconBmp == null)
                        {
                            iconBmp = Win32.ExtractIconBitmapOnce(pidl, parsePath);
                            if (iconBmp != null)
                            {
                                try { iconBmp.Save(pngPath, ImageFormat.Png); } catch { }
                            }
                        }

                        SpatialDesktopItem item = new SpatialDesktopItem
                        {
                            Key = key,
                            DisplayName = dispName,
                            ParsingPath = parsePath ?? "",
                            PhysX = pt.X,
                            PhysY = pt.Y,
                            IconPngName = pngName,
                            IconBitmap = iconBmp
                        };
                        UpdateHitRect(item);
                        _items.Add(item);
                    }
                    finally
                    {
                        Win32.CoTaskMemFree(pidl);
                    }
                }
            });

            foreach (Bitmap unused in prevIcons.Values)
            {
                if (unused != null) unused.Dispose();
            }

            if (minX < 300) _gridOriginX = minX;
            if (minY < 300) _gridOriginY = minY;
            RecalcGridBounds();
            SaveLocalDiskCache();
        }

        private void CheckIfDesktopCountChangedQuietly()
        {
            int explorerCount = -1;
            Win32.WithDesktopFolderView(delegate(Win32.IFolderView fv)
            {
                int c;
                if (fv.ItemCount(0, out c) == 0) explorerCount = c;
            });
            if (explorerCount >= 0 && explorerCount != _items.Count)
            {
                SyncWithExplorerAndSaveCache();
                AppendNewItemsToBaseline();
            }
        }

        private void RecalcGridBounds()
        {
            _gridCols = Math.Max(1, (_screenW - _gridOriginX + (_gridStepX / 2)) / _gridStepX);
            _gridRows = Math.Max(1, (_screenH - _gridOriginY + 40) / _gridStepY);
        }

        private void ClearItems()
        {
            foreach (SpatialDesktopItem it in _items)
            {
                if (it.IconBitmap != null)
                {
                    it.IconBitmap.Dispose();
                    it.IconBitmap = null;
                }
            }
            _items.Clear();
        }

        private void UpdateHitRect(SpatialDesktopItem item)
        {
            int tileW = (int)Math.Round(76 * _dpiScale);
            int tileH = (int)Math.Round(84 * _dpiScale);
            int clampedX = Math.Max(0, Math.Min(_screenW - tileW - 4, item.PhysX));
            int clampedY = Math.Max(0, Math.Min(_screenH - tileH - 4, item.PhysY));
            item.HitRect = new Rectangle(clampedX, clampedY, tileW, tileH);
        }

        // --- Rendering Single 32bppPremultipliedARGB Framebuffer ---
        private void EnsureBackBuffer()
        {
            if (_backBuffer == null || _backBuffer.Width != _screenW || _backBuffer.Height != _screenH)
            {
                if (_backBuffer != null) _backBuffer.Dispose();
                _backBuffer = new Bitmap(_screenW, _screenH, PixelFormat.Format32bppPArgb);
            }
        }

        private void RedrawLayeredSurface(int currentTopY)
        {
            if (!IsHandleCreated) return;
            EnsureBackBuffer();

            using (Graphics g = Graphics.FromImage(_backBuffer))
            {
                g.CompositingMode = CompositingMode.SourceCopy;
                g.Clear(Color.Transparent);
                g.CompositingMode = CompositingMode.SourceOver;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;

                // 1. Translucent smoked-glass gradient backdrop
                int aTop = Math.Max(2, Math.Min(245, _cfg.BackdropAlpha));
                int aBot = Math.Max(2, Math.Min(252, (int)Math.Round(aTop * 1.14)));
                Color cTop, cBot;
                if (_cfg.GlassTintIndex == 2)
                {
                    cTop = Color.FromArgb(aTop, 22, 13, 26);
                    cBot = Color.FromArgb(aBot, 11, 8, 17);
                }
                else if (_cfg.GlassTintIndex == 3)
                {
                    cTop = Color.FromArgb(aTop, 6, 17, 32);
                    cBot = Color.FromArgb(aBot, 5, 10, 21);
                }
                else
                {
                    cTop = Color.FromArgb(aTop, 7, 9, 17);
                    cBot = Color.FromArgb(aBot, 5, 7, 14);
                }

                using (LinearGradientBrush bg = new LinearGradientBrush(
                    new Point(0, 0), new Point(0, _screenH), cTop, cBot))
                {
                    g.FillRectangle(bg, 0, 0, _screenW, _screenH);
                }

                // 2. Grid ghost preview when dragging in Grid Mode
                if (_isDragging && _dragItem != null && _cfg.GridSnapMode)
                {
                    int gc = PhysToGridCol(_dragCurX);
                    int gr = PhysToGridRow(_dragCurY);
                    int gx = Math.Min(_screenW - (int)(78 * _dpiScale), GridColToPhysX(gc));
                    int gy = Math.Min(_screenH - (int)(84 * _dpiScale), GridRowToPhysY(gr));
                    Rectangle ghostRect = new Rectangle(gx, gy, (int)(72 * _dpiScale), (int)(78 * _dpiScale));
                    using (GraphicsPath gp = RoundedRect(ghostRect, (int)(8 * _dpiScale)))
                    using (SolidBrush gb = new SolidBrush(Color.FromArgb(22, 255, 255, 255)))
                    using (Pen gPen = new Pen(Color.FromArgb(55, 255, 255, 255), 1.5f))
                    {
                        g.FillPath(gb, gp);
                        g.DrawPath(gPen, gp);
                    }
                }

                // 3. Draw all 48 Desktop Icons & Clean Unboxed White Labels
                int iconPx = (int)Math.Round(44 * _dpiScale);
                using (Font font = new Font("Segoe UI", 8.75f, FontStyle.Regular))
                using (StringFormat sf = new StringFormat())
                using (SolidBrush whiteBrush = new SolidBrush(Color.White))
                using (SolidBrush shadowBrush = new SolidBrush(Color.FromArgb(220, 0, 0, 0)))
                using (SolidBrush dimWhite = new SolidBrush(Color.FromArgb(48, 255, 255, 255)))
                using (SolidBrush hoverBrush = new SolidBrush(Color.FromArgb(24, 255, 255, 255)))
                using (SolidBrush matchBrush = new SolidBrush(Color.FromArgb(46, 255, 255, 255)))
                {
                    sf.Alignment = StringAlignment.Center;
                    sf.LineAlignment = StringAlignment.Near;
                    sf.Trimming = StringTrimming.EllipsisCharacter;

                    bool filtering = !string.IsNullOrEmpty(_typeBuffer);

                    foreach (SpatialDesktopItem it in _items)
                    {
                        if (_isDragging && it == _dragItem) continue;
                        DrawSingleItem(g, it, it.HitRect, iconPx, font, sf, whiteBrush, shadowBrush, dimWhite, hoverBrush, matchBrush, filtering);
                    }

                    // Draw dragged item on top
                    if (_isDragging && _dragItem != null)
                    {
                        Rectangle dragRect = new Rectangle(_dragCurX, _dragCurY, _dragItem.HitRect.Width, _dragItem.HitRect.Height);
                        DrawSingleItem(g, _dragItem, dragRect, iconPx, font, sf, whiteBrush, shadowBrush, dimWhite, hoverBrush, matchBrush, false);
                    }

                    // Type-to-find or HUD toast pill at top-center (toast does NOT dim icons!)
                    string hudBadge = filtering ? _typeBuffer : _toastText;
                    if (!string.IsNullOrEmpty(hudBadge))
                    {
                        SizeF tsz = g.MeasureString(hudBadge, font);
                        int pw = (int)tsz.Width + (int)(32 * _dpiScale);
                        int ph = (int)tsz.Height + (int)(12 * _dpiScale);
                        Rectangle pillR = new Rectangle((_screenW - pw) / 2, (int)(20 * _dpiScale), pw, ph);
                        using (GraphicsPath pp = RoundedRect(pillR, ph / 2))
                        using (SolidBrush pb = new SolidBrush(Color.FromArgb(228, 14, 11, 24)))
                        using (Pen pPen = new Pen(Color.FromArgb(145, 245, 169, 66), 1.5f))
                        {
                            g.FillPath(pb, pp);
                            g.DrawPath(pPen, pp);
                        }
                        g.DrawString(hudBadge, font, whiteBrush, new RectangleF(pillR.X, pillR.Y + (int)(5 * _dpiScale), pillR.Width, pillR.Height), sf);
                    }
                }
            }

            Win32.SetLayeredBitmap(Handle, _backBuffer, 0, currentTopY);
        }

        private void DrawSingleItem(Graphics g, SpatialDesktopItem it, Rectangle rect, int iconPx,
            Font font, StringFormat sf, SolidBrush whiteBrush, SolidBrush shadowBrush, SolidBrush dimWhite,
            SolidBrush hoverBrush, SolidBrush matchBrush, bool filtering)
        {
            bool dim = filtering && (it.DisplayName.IndexOf(_typeBuffer, StringComparison.CurrentCultureIgnoreCase) < 0);

            if (it == _selectedItem && filtering)
            {
                using (GraphicsPath gp = RoundedRect(rect, (int)(7 * _dpiScale)))
                    g.FillPath(matchBrush, gp);
            }
            else if (it == _hoverItem && !_isDragging)
            {
                using (GraphicsPath gp = RoundedRect(rect, (int)(7 * _dpiScale)))
                    g.FillPath(hoverBrush, gp);
            }

            int iconX = rect.X + (rect.Width - iconPx) / 2;
            int iconY = rect.Y + (int)(4 * _dpiScale);

            if (it.IconBitmap != null)
            {
                if (dim)
                {
                    ColorMatrix cm = new ColorMatrix { Matrix33 = 0.2f };
                    using (ImageAttributes ia = new ImageAttributes())
                    {
                        ia.SetColorMatrix(cm);
                        g.DrawImage(it.IconBitmap, new Rectangle(iconX, iconY, iconPx, iconPx),
                            0, 0, it.IconBitmap.Width, it.IconBitmap.Height, GraphicsUnit.Pixel, ia);
                    }
                }
                else
                {
                    g.DrawImage(it.IconBitmap, iconX, iconY, iconPx, iconPx);
                }
            }

            int textTop = iconY + iconPx + (int)(4 * _dpiScale);
            int extraW = (int)(6 * _dpiScale);
            RectangleF textRect = new RectangleF(rect.X - extraW, textTop, rect.Width + extraW * 2, (int)(36 * _dpiScale));
            RectangleF shadowRect = new RectangleF(textRect.X + 1.5f, textRect.Y + 1.5f, textRect.Width, textRect.Height);

            if (!dim) g.DrawString(it.DisplayName, font, shadowBrush, shadowRect, sf);
            g.DrawString(it.DisplayName, font, dim ? dimWhite : whiteBrush, textRect, sf);
        }

        private static GraphicsPath RoundedRect(Rectangle r, int radius)
        {
            GraphicsPath path = new GraphicsPath();
            int d = radius * 2;
            path.AddArc(r.X, r.Y, d, d, 180, 90);
            path.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            path.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            path.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }

        // --- Slide-Down / Slide-Up (Zero Redraws During Motion, SW_HIDE & Free Backbuffer on Close!) ---
        public void ToggleVeil()
        {
            if (_isOpen) SlideUp();
            else SlideDown();
        }

        public void SlideDown()
        {
            if (_isOpen && !_isAnimating) return;

            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            _screenW = wa.Width;
            _screenH = wa.Height;

            _typeBuffer = "";
            _toastText = "";
            _selectedItem = null;
            _hoverItem = null;

            // Render single layered frame at Y = -_screenH, show & slide via DWM sprite SetWindowPos!
            RedrawLayeredSurface(-_screenH);
            Win32.SetWindowPos(Handle, Win32.HWND_TOPMOST, 0, -_screenH, _screenW, _screenH, Win32.SWP_SHOWWINDOW);
            Win32.SetForegroundWindow(Handle);
            Focus();

            _isOpen = true;
            _animOpening = true;
            _animClock = Stopwatch.StartNew();
            _isAnimating = true;
            _animTimer.Start();
        }

        public void SlideUp()
        {
            if (!_isOpen) return;
            _isOpen = false;
            _animOpening = false;
            _isDragging = false;
            _dragItem = null;
            _typeBuffer = "";
            _toastText = "";
            _selectedItem = null;
            if (_activeMenu != null) { try { _activeMenu.Close(); } catch { } _activeMenu = null; }

            _animClock = Stopwatch.StartNew();
            _isAnimating = true;
            _animTimer.Start();
        }

        private void OnAnimTick(object sender, EventArgs e)
        {
            double dur = _animOpening ? 155.0 : 125.0;
            double t = Math.Min(1.0, _animClock.Elapsed.TotalMilliseconds / dur);

            int targetY;
            if (_animOpening)
            {
                double inv = 1.0 - t;
                double eased = 1.0 - (inv * inv * inv * inv);
                targetY = (int)Math.Round(-_screenH * (1.0 - eased));
            }
            else
            {
                double eased = t * t * t;
                targetY = (int)Math.Round((-_screenH - 20) * eased);
            }

            Win32.SetWindowPos(Handle, IntPtr.Zero, 0, targetY, 0, 0,
                Win32.SWP_NOSIZE | Win32.SWP_NOZORDER | Win32.SWP_NOACTIVATE);

            if (t >= 1.0)
            {
                _animTimer.Stop();
                _isAnimating = false;
                if (!_animOpening)
                {
                    // Hide window & release 17.5 MB backbuffer RAM while closed so idle RAM stays ~18-22 MB!
                    Win32.ShowWindow(Handle, 0 /* SW_HIDE */);
                    if (_backBuffer != null)
                    {
                        _backBuffer.Dispose();
                        _backBuffer = null;
                    }
                    UpdateSensorVisibilityNow();
                }
            }
        }

        // --- Mouse & Drag Interactions ---
        private SpatialDesktopItem HitTest(Point pt)
        {
            for (int i = _items.Count - 1; i >= 0; i--)
            {
                if (_items[i].HitRect.Contains(pt)) return _items[i];
            }
            return null;
        }

        private void OnVeilMouseMove(object sender, MouseEventArgs e)
        {
            if (!_isOpen || _isAnimating) return;

            if (_dragItem != null && e.Button == MouseButtons.Left)
            {
                int dx = e.X - _dragStartMouse.X;
                int dy = e.Y - _dragStartMouse.Y;
                if (!_isDragging && (Math.Abs(dx) > 8 || Math.Abs(dy) > 8))
                {
                    _isDragging = true;
                }
                if (_isDragging)
                {
                    _dragCurX = Math.Max(0, Math.Min(_screenW - _dragItem.HitRect.Width, _dragOrigX + dx));
                    _dragCurY = Math.Max(0, Math.Min(_screenH - _dragItem.HitRect.Height, _dragOrigY + dy));
                    RedrawLayeredSurface(0);
                }
                return;
            }

            SpatialDesktopItem hit = HitTest(e.Location);
            if (hit != _hoverItem)
            {
                _hoverItem = hit;
                RedrawLayeredSurface(0);
            }
        }

        private void OnVeilMouseDown(object sender, MouseEventArgs e)
        {
            if (!_isOpen) return;
            SpatialDesktopItem hit = HitTest(e.Location);

            if (e.Button == MouseButtons.Right)
            {
                ShowCustomContextMenu(hit, PointToScreen(e.Location));
                return;
            }

            if (e.Button == MouseButtons.Left)
            {
                if (hit == null)
                {
                    SlideUp();
                    return;
                }

                _dragItem = hit;
                _isDragging = false;
                _dragStartMouse = e.Location;
                _dragOrigX = hit.HitRect.X;
                _dragOrigY = hit.HitRect.Y;
                _dragCurX = _dragOrigX;
                _dragCurY = _dragOrigY;
            }
        }

        private void OnVeilMouseUp(object sender, MouseEventArgs e)
        {
            if (e.Button != MouseButtons.Left || _dragItem == null) return;
            SpatialDesktopItem item = _dragItem;
            bool wasDrag = _isDragging;
            _dragItem = null;
            _isDragging = false;

            if (wasDrag)
            {
                if (_cfg.GridSnapMode)
                {
                    PlaceOnGridWithAutoShift(item, _dragCurX, _dragCurY);
                }
                else
                {
                    item.PhysX = _dragCurX;
                    item.PhysY = _dragCurY;
                    UpdateHitRect(item);
                    RedrawLayeredSurface(0);
                    SaveLocalDiskCache();
                    CommitPositionsAsync(new List<SpatialDesktopItem> { item });
                }
            }
            else if (_cfg.SingleClickLaunch)
            {
                LaunchItemAsync(item, false);
            }
        }

        private void OnVeilMouseDoubleClick(object sender, MouseEventArgs e)
        {
            if (e.Button != MouseButtons.Left || _cfg.SingleClickLaunch) return;
            SpatialDesktopItem hit = HitTest(e.Location);
            if (hit != null)
            {
                _dragItem = null;
                _isDragging = false;
                LaunchItemAsync(hit, false);
            }
        }

        private void OnVeilMouseWheel(object sender, MouseEventArgs e)
        {
            if ((Control.ModifierKeys & Keys.Control) != 0)
            {
                int step = (e.Delta > 0) ? -12 : 12;
                _cfg.BackdropAlpha = Math.Max(2, Math.Min(245, _cfg.BackdropAlpha + step));
                SaveConfig();
                int pct = (int)Math.Round((1.0 - (_cfg.BackdropAlpha / 245.0)) * 100.0);
                _toastText = "Прозорість фону: " + pct + "%";
                _toastTimer.Stop();
                _toastTimer.Start();
                RedrawLayeredSurface(0);
                return;
            }
            if (e.Delta > 0 && _isOpen) SlideUp();
        }

        private void OnVeilKeyDown(object sender, KeyEventArgs e)
        {
            if (!_isOpen) return;
            if (e.KeyCode == Keys.Escape)
            {
                if (!string.IsNullOrEmpty(_typeBuffer))
                {
                    _typeBuffer = "";
                    _selectedItem = null;
                    RedrawLayeredSurface(0);
                }
                else
                {
                    SlideUp();
                }
                e.Handled = true;
            }
            else if (e.KeyCode == Keys.Enter && _selectedItem != null)
            {
                LaunchItemAsync(_selectedItem, false);
                e.Handled = true;
            }
            else if (e.KeyCode == Keys.Back && !string.IsNullOrEmpty(_typeBuffer))
            {
                _typeBuffer = _typeBuffer.Substring(0, _typeBuffer.Length - 1);
                UpdateQuickSearchMatch();
                RedrawLayeredSurface(0);
                e.Handled = true;
            }
        }

        private void OnVeilKeyPress(object sender, KeyPressEventArgs e)
        {
            if (!_isOpen || char.IsControl(e.KeyChar)) return;
            _typeBuffer += e.KeyChar;
            _typeResetTimer.Stop();
            _typeResetTimer.Start();
            UpdateQuickSearchMatch();
            RedrawLayeredSurface(0);
        }

        private void UpdateQuickSearchMatch()
        {
            _selectedItem = null;
            if (string.IsNullOrEmpty(_typeBuffer)) return;
            foreach (SpatialDesktopItem it in _items)
            {
                if (it.DisplayName.IndexOf(_typeBuffer, StringComparison.CurrentCultureIgnoreCase) >= 0)
                {
                    _selectedItem = it;
                    break;
                }
            }
        }

        // --- Instant Non-Blocking App Launch (SlideUp FIRST, Process.Start on background thread!) ---
        private void LaunchItemAsync(SpatialDesktopItem item, bool asAdmin)
        {
            string path = item.ParsingPath;
            if (string.IsNullOrEmpty(path)) return;

            // 1. Immediately slide curtain up so UI never blocks waiting for SmartScreen / Malwarebytes / Steam!
            SlideUp();

            // 2. Launch completely off the UI thread with clean working directory
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    if (path.StartsWith("::", StringComparison.Ordinal))
                    {
                        Process.Start("explorer.exe", path);
                    }
                    else
                    {
                        ProcessStartInfo psi = new ProcessStartInfo(path);
                        psi.UseShellExecute = true;
                        string dir = Path.GetDirectoryName(path);
                        if (!string.IsNullOrEmpty(dir) && Directory.Exists(dir))
                            psi.WorkingDirectory = dir;
                        if (asAdmin) psi.Verb = "runas";
                        Process.Start(psi);
                    }
                }
                catch { }
            });
        }

        // --- Grid Auto-Shift & Baseline Restore ---
        private int PhysToGridCol(int x)
        {
            int c = (int)Math.Round((double)(x - _gridOriginX) / _gridStepX);
            return Math.Max(0, Math.Min(_gridCols - 1, c));
        }

        private int PhysToGridRow(int y)
        {
            int r = (int)Math.Round((double)(y - _gridOriginY) / _gridStepY);
            return Math.Max(0, Math.Min(_gridRows - 1, r));
        }

        private int GridColToPhysX(int c) { return _gridOriginX + c * _gridStepX; }
        private int GridRowToPhysY(int r) { return _gridOriginY + r * _gridStepY; }

        private void PlaceOnGridWithAutoShift(SpatialDesktopItem movedItem, int dropX, int dropY)
        {
            int origCol = PhysToGridCol(movedItem.PhysX);
            int origRow = PhysToGridRow(movedItem.PhysY);
            int targetCol = PhysToGridCol(dropX);
            int targetRow = PhysToGridRow(dropY);

            int total = _gridCols * _gridRows;
            SpatialDesktopItem[] cells = new SpatialDesktopItem[total];

            foreach (SpatialDesktopItem it in _items)
            {
                if (it == movedItem) continue;
                int idx = PhysToGridCol(it.PhysX) * _gridRows + PhysToGridRow(it.PhysY);
                if (cells[idx] == null) cells[idx] = it;
                else
                {
                    int free = FindNearestFreeSlot(cells, idx);
                    if (free >= 0) cells[free] = it;
                }
            }

            int targetIdx = targetCol * _gridRows + targetRow;
            int origIdx = origCol * _gridRows + origRow;

            if (cells[targetIdx] == null)
            {
                cells[targetIdx] = movedItem;
            }
            else if (targetCol == origCol && cells[origIdx] == null && origRow != targetRow)
            {
                if (targetRow < origRow)
                {
                    int gapR = origRow;
                    for (int r = targetRow + 1; r <= origRow; r++)
                        if (cells[targetCol * _gridRows + r] == null) { gapR = r; break; }
                    for (int r = gapR; r > targetRow; r--)
                        cells[targetCol * _gridRows + r] = cells[targetCol * _gridRows + (r - 1)];
                }
                else
                {
                    int gapR = origRow;
                    for (int r = targetRow - 1; r >= origRow; r--)
                        if (cells[targetCol * _gridRows + r] == null) { gapR = r; break; }
                    for (int r = gapR; r < targetRow; r++)
                        cells[targetCol * _gridRows + r] = cells[targetCol * _gridRows + (r + 1)];
                }
                cells[targetIdx] = movedItem;
            }
            else
            {
                int freeFwd = -1;
                for (int idx = targetIdx + 1; idx < total; idx++)
                    if (cells[idx] == null) { freeFwd = idx; break; }
                if (freeFwd >= 0)
                {
                    for (int idx = freeFwd; idx > targetIdx; idx--) cells[idx] = cells[idx - 1];
                    cells[targetIdx] = movedItem;
                }
                else
                {
                    int freeBwd = -1;
                    for (int idx = targetIdx - 1; idx >= 0; idx--)
                        if (cells[idx] == null) { freeBwd = idx; break; }
                    if (freeBwd >= 0)
                    {
                        for (int idx = freeBwd; idx < targetIdx; idx++) cells[idx] = cells[idx + 1];
                        cells[targetIdx] = movedItem;
                    }
                }
            }

            List<SpatialDesktopItem> changed = new List<SpatialDesktopItem>();
            for (int idx = 0; idx < total; idx++)
            {
                SpatialDesktopItem it = cells[idx];
                if (it == null) continue;
                int nx = GridColToPhysX(idx / _gridRows);
                int ny = GridRowToPhysY(idx % _gridRows);
                if (it == movedItem || it.PhysX != nx || it.PhysY != ny)
                {
                    it.PhysX = nx;
                    it.PhysY = ny;
                    UpdateHitRect(it);
                    changed.Add(it);
                }
            }

            RedrawLayeredSurface(0);
            SaveLocalDiskCache();
            if (changed.Count > 0) CommitPositionsAsync(changed);
        }

        private static int FindNearestFreeSlot(SpatialDesktopItem[] cells, int start)
        {
            for (int d = 1; d < cells.Length; d++)
            {
                if (start + d < cells.Length && cells[start + d] == null) return start + d;
                if (start - d >= 0 && cells[start - d] == null) return start - d;
            }
            return -1;
        }

        private void AlignAllToGridNow()
        {
            int total = _gridCols * _gridRows;
            SpatialDesktopItem[] cells = new SpatialDesktopItem[total];
            List<SpatialDesktopItem> changed = new List<SpatialDesktopItem>();
            foreach (SpatialDesktopItem it in _items)
            {
                int idx = PhysToGridCol(it.PhysX) * _gridRows + PhysToGridRow(it.PhysY);
                if (cells[idx] != null) idx = FindNearestFreeSlot(cells, idx);
                if (idx < 0) continue;
                cells[idx] = it;
                int nx = GridColToPhysX(idx / _gridRows);
                int ny = GridRowToPhysY(idx % _gridRows);
                if (it.PhysX != nx || it.PhysY != ny)
                {
                    it.PhysX = nx;
                    it.PhysY = ny;
                    UpdateHitRect(it);
                    changed.Add(it);
                }
            }
            RedrawLayeredSurface(0);
            SaveLocalDiskCache();
            if (changed.Count > 0) CommitPositionsAsync(changed);
        }

        private void CommitPositionsAsync(List<SpatialDesktopItem> changed)
        {
            BeginInvoke(new Action(delegate
            {
                Win32.WithDesktopFolderView(delegate(Win32.IFolderView fv)
                {
                    List<IntPtr> pidls = new List<IntPtr>();
                    List<Win32.POINT> pts = new List<Win32.POINT>();
                    try
                    {
                        foreach (SpatialDesktopItem it in changed)
                        {
                            if (string.IsNullOrEmpty(it.ParsingPath)) continue;
                            IntPtr pidl;
                            uint attrs;
                            if (Win32.SHParseDisplayName(it.ParsingPath, IntPtr.Zero, out pidl, 0, out attrs) == 0 && pidl != IntPtr.Zero)
                            {
                                pidls.Add(pidl);
                                pts.Add(new Win32.POINT { X = it.PhysX, Y = it.PhysY });
                            }
                        }
                        if (pidls.Count > 0)
                        {
                            fv.SelectAndPositionItems((uint)pidls.Count, pidls.ToArray(), pts.ToArray(), 0x00000040);
                        }
                    }
                    finally
                    {
                        foreach (IntPtr p in pidls) Win32.CoTaskMemFree(p);
                    }
                });
            }));
        }

        private void SaveCurrentAsBaseline()
        {
            try
            {
                List<SavedIconPos> snap = new List<SavedIconPos>();
                foreach (SpatialDesktopItem it in _items)
                    snap.Add(new SavedIconPos { Key = it.Key, PhysX = it.PhysX, PhysY = it.PhysY });
                JavaScriptSerializer ser = new JavaScriptSerializer();
                File.WriteAllText(_baselinePath, ser.Serialize(snap));
            }
            catch { }
        }

        private void AppendNewItemsToBaseline()
        {
            try
            {
                if (!File.Exists(_baselinePath)) { SaveCurrentAsBaseline(); return; }
                JavaScriptSerializer ser = new JavaScriptSerializer();
                List<SavedIconPos> snap = ser.Deserialize<List<SavedIconPos>>(File.ReadAllText(_baselinePath)) ?? new List<SavedIconPos>();
                HashSet<string> seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                foreach (SavedIconPos p in snap) if (!string.IsNullOrEmpty(p.Key)) seen.Add(p.Key);
                bool added = false;
                foreach (SpatialDesktopItem it in _items)
                {
                    if (!string.IsNullOrEmpty(it.Key) && !seen.Contains(it.Key))
                    {
                        snap.Add(new SavedIconPos { Key = it.Key, PhysX = it.PhysX, PhysY = it.PhysY });
                        seen.Add(it.Key);
                        added = true;
                    }
                }
                if (added) File.WriteAllText(_baselinePath, ser.Serialize(snap));
            }
            catch { }
        }

        private void RestoreBaselinePositions()
        {
            try
            {
                if (!File.Exists(_baselinePath)) return;
                JavaScriptSerializer ser = new JavaScriptSerializer();
                List<SavedIconPos> snap = ser.Deserialize<List<SavedIconPos>>(File.ReadAllText(_baselinePath));
                if (snap == null) return;
                Dictionary<string, SavedIconPos> map = new Dictionary<string, SavedIconPos>(StringComparer.OrdinalIgnoreCase);
                foreach (SavedIconPos p in snap)
                    if (!string.IsNullOrEmpty(p.Key) && !map.ContainsKey(p.Key)) map[p.Key] = p;

                List<SpatialDesktopItem> changed = new List<SpatialDesktopItem>();
                foreach (SpatialDesktopItem it in _items)
                {
                    SavedIconPos s;
                    if (map.TryGetValue(it.Key, out s) && (it.PhysX != s.PhysX || it.PhysY != s.PhysY))
                    {
                        it.PhysX = s.PhysX;
                        it.PhysY = s.PhysY;
                        UpdateHitRect(it);
                        changed.Add(it);
                    }
                }
                RedrawLayeredSurface(0);
                SaveLocalDiskCache();
                if (changed.Count > 0) CommitPositionsAsync(changed);
            }
            catch { }
        }

        // --- Quiet FileSystemWatchers (ONLY FileName | DirectoryName, 1.2s debounce) ---
        private void SetupFileWatchers()
        {
            _fswDebounce = new System.Windows.Forms.Timer { Interval = 1200 };
            _fswDebounce.Tick += delegate
            {
                _fswDebounce.Stop();
                if (_dragItem == null)
                {
                    SyncWithExplorerAndSaveCache();
                    AppendNewItemsToBaseline();
                    if (_isOpen) RedrawLayeredSurface(0);
                }
            };

            _fswUser = CreateWatcher(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory));
            _fswPub = CreateWatcher(Environment.GetFolderPath(Environment.SpecialFolder.CommonDesktopDirectory));
        }

        private FileSystemWatcher CreateWatcher(string dir)
        {
            try
            {
                if (string.IsNullOrEmpty(dir) || !Directory.Exists(dir)) return null;
                FileSystemWatcher fsw = new FileSystemWatcher(dir);
                fsw.NotifyFilter = NotifyFilters.FileName | NotifyFilters.DirectoryName;
                FileSystemEventHandler h = delegate
                {
                    if (IsHandleCreated) BeginInvoke(new Action(delegate { _fswDebounce.Stop(); _fswDebounce.Start(); }));
                };
                fsw.Created += h;
                fsw.Deleted += h;
                fsw.Renamed += delegate
                {
                    if (IsHandleCreated) BeginInvoke(new Action(delegate { _fswDebounce.Stop(); _fswDebounce.Start(); }));
                };
                fsw.EnableRaisingEvents = true;
                return fsw;
            }
            catch { return null; }
        }

        private void OnFilesDropped(object sender, DragEventArgs e)
        {
            try
            {
                if (!e.Data.GetDataPresent(DataFormats.FileDrop)) return;
                string[] files = (string[])e.Data.GetData(DataFormats.FileDrop);
                if (files == null) return;
                string desk = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
                foreach (string src in files)
                {
                    string name = Path.GetFileName(src);
                    if (string.IsNullOrEmpty(name)) continue;
                    string dest = Path.Combine(desk, name);
                    if (File.Exists(src) && !File.Exists(dest)) File.Copy(src, dest, false);
                }
            }
            catch { }
        }

        // --- Custom Redesigned Aether Eclipse Context Menus ---
        private void ShowCustomContextMenu(SpatialDesktopItem hit, Point screenPt)
        {
            if (_activeMenu != null)
            {
                try { _activeMenu.Close(); } catch { }
                _activeMenu = null;
            }

            List<AetherMenuRow> rows = new List<AetherMenuRow>();

            if (hit != null)
            {
                _contextItem = hit;
                rows.Add(new AetherMenuRow { Kind = "header", Text = hit.DisplayName });
                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "▶",
                    Text = "Відкрити",
                    IsAccent = true,
                    OnClick = delegate { if (_contextItem != null) LaunchItemAsync(_contextItem, false); }
                });
                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "✦",
                    Text = "Запустити від адміністратора",
                    OnClick = delegate { if (_contextItem != null) LaunchItemAsync(_contextItem, true); }
                });
                if (!string.IsNullOrEmpty(hit.ParsingPath) && !hit.ParsingPath.StartsWith("::"))
                {
                    rows.Add(new AetherMenuRow { Kind = "sep" });
                    rows.Add(new AetherMenuRow
                    {
                        Kind = "action",
                        IconGlyph = "❐",
                        Text = "Показати в Провіднику",
                        OnClick = delegate
                        {
                            if (_contextItem != null && !string.IsNullOrEmpty(_contextItem.ParsingPath))
                            {
                                SlideUp();
                                string p = _contextItem.ParsingPath;
                                ThreadPool.QueueUserWorkItem(delegate { try { Process.Start("explorer.exe", "/select,\"" + p + "\""); } catch { } });
                            }
                        }
                    });
                }
            }
            else
            {
                rows.Add(new AetherMenuRow { Kind = "seg" });
                rows.Add(new AetherMenuRow { Kind = "slider" });
                rows.Add(new AetherMenuRow { Kind = "swatches" });
                rows.Add(new AetherMenuRow { Kind = "sep" });

                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "↩",
                    Text = "Повернути іконки на початкові місця",
                    IsAccent = true,
                    OnClick = delegate { RestoreBaselinePositions(); }
                });
                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "◈",
                    Text = "Запам'ятати поточну розкладку",
                    OnClick = delegate
                    {
                        SaveCurrentAsBaseline();
                        _toastText = "Розкладку збережено як базову";
                        _toastTimer.Stop();
                        _toastTimer.Start();
                        if (_isOpen) RedrawLayeredSurface(0);
                    }
                });
                rows.Add(new AetherMenuRow { Kind = "sep" });

                rows.Add(new AetherMenuRow
                {
                    Kind = "toggle",
                    IconGlyph = "◉",
                    Text = "Відкривати одним кліком",
                    GetChecked = delegate { return _cfg.SingleClickLaunch; },
                    OnToggle = delegate(bool v) { _cfg.SingleClickLaunch = v; SaveConfig(); }
                });
                rows.Add(new AetherMenuRow
                {
                    Kind = "toggle",
                    IconGlyph = "▔",
                    Text = "Верхня плашка на столі",
                    GetChecked = delegate { return _cfg.TopEdgeTriggerEnabled; },
                    OnToggle = delegate(bool v) { _cfg.TopEdgeTriggerEnabled = v; SaveConfig(); UpdateSensorVisibilityNow(); }
                });
                rows.Add(new AetherMenuRow
                {
                    Kind = "toggle",
                    IconGlyph = "⚡",
                    Text = "Автозапуск із Windows",
                    GetChecked = delegate { return IsStartupEnabled(); },
                    OnToggle = delegate(bool v) { SetStartupEnabled(v); }
                });
                rows.Add(new AetherMenuRow { Kind = "sep" });

                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "+",
                    Text = "Створити папку на столі",
                    OnClick = delegate
                    {
                        try
                        {
                            string desk = Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
                            string target = Path.Combine(desk, "Нова папка");
                            int n = 2;
                            while (Directory.Exists(target)) { target = Path.Combine(desk, "Нова папка (" + n + ")"); n++; }
                            Directory.CreateDirectory(target);
                        }
                        catch { }
                    }
                });
                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "↻",
                    Text = "Оновити іконки з Windows",
                    OnClick = delegate { SyncWithExplorerAndSaveCache(); if (_isOpen) RedrawLayeredSurface(0); }
                });
                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "⊞",
                    Text = "Показати/сховати іконки Windows",
                    OnClick = delegate { Win32.ToggleClassicDesktopIcons(); }
                });
                rows.Add(new AetherMenuRow { Kind = "sep" });
                rows.Add(new AetherMenuRow
                {
                    Kind = "action",
                    IconGlyph = "✕",
                    Text = "Вийти з Desktop 2.0",
                    IsDanger = true,
                    OnClick = delegate { Application.Exit(); }
                });
            }

            _menuOpen = true;
            AetherContextMenuForm menu = new AetherContextMenuForm(
                _dpiScale,
                rows,
                delegate { return _cfg.BackdropAlpha; },
                delegate(int newAlpha)
                {
                    _cfg.BackdropAlpha = newAlpha;
                    SaveConfig();
                    if (_isOpen) RedrawLayeredSurface(0);
                },
                delegate { return _cfg.GlassTintIndex; },
                delegate(int newTint)
                {
                    _cfg.GlassTintIndex = newTint;
                    SaveConfig();
                    if (_isOpen) RedrawLayeredSurface(0);
                },
                delegate { return _cfg.GridSnapMode; },
                delegate(bool isGrid)
                {
                    _cfg.GridSnapMode = isGrid;
                    SaveConfig();
                    if (isGrid) AlignAllToGridNow();
                });

            menu.FormClosed += delegate
            {
                _activeMenu = null;
                _menuOpen = false;
                if (_isOpen)
                {
                    Win32.SetForegroundWindow(Handle);
                    Focus();
                }
            };

            _activeMenu = menu;
            menu.ShowAt(screenPt);
        }

        public static bool IsStartupEnabled()
        {
            try
            {
                using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(RUN_REG_KEY, false))
                    return rk != null && rk.GetValue(RUN_VALUE_NAME) != null;
            }
            catch { return false; }
        }

        public static void SetStartupEnabled(bool enable)
        {
            try
            {
                using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(RUN_REG_KEY, true))
                {
                    if (rk == null) return;
                    if (enable) rk.SetValue(RUN_VALUE_NAME, "\"" + Process.GetCurrentProcess().MainModule.FileName + "\"");
                    else rk.DeleteValue(RUN_VALUE_NAME, false);
                }
            }
            catch { }
        }
    }

    public static class Program
    {
        [STAThread]
        public static void Main(string[] args)
        {
            try { Win32.SetProcessDPIAware(); } catch { }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);

            uint toggleMsg = Win32.RegisterWindowMessage("WM_AETHER_DESKTOP2_TOGGLE");
            bool createdNew;
            using (Mutex mutex = new Mutex(true, @"Local\AetherDesktop2PortalMutex", out createdNew))
            {
                if (!createdNew)
                {
                    Win32.PostMessage(new IntPtr(0xffff), toggleMsg, IntPtr.Zero, IntPtr.Zero);
                    return;
                }
                Application.Run(new DesktopVeilForm(toggleMsg));
            }
        }
    }
}
