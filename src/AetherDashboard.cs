using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Management;
using System.Net;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Win32;
using Windows.Foundation;
using Windows.Media.Control;
using Windows.Storage;
using Windows.Storage.Streams;
using Windows.System.UserProfile;
using Point = System.Drawing.Point;
using Size = System.Drawing.Size;

namespace AetherDashboard
{
    public class DashboardConfig
    {
        public int ThemeIndex { get; set; }
        public DashboardConfig() { ThemeIndex = 0; }
    }

    public class DashTheme
    {
        public string Name;
        public Color SwatchColor;
        public bool IsLiquidGlass;
        public Color BgTop;
        public Color BgBot;
        public Color SubTop;
        public Color SubBot;
        public Color RimTop;
        public Color RimMid;
        public Color RimBot;
        public Color SubRim;
        public Color Accent1;
        public Color Accent2;
        public Color CpuCol;
        public Color RamCol;
        public Color BatCol;
        public Color TextMain;
        public Color TextSub;
    }

    public class DashMediaSnap
    {
        public bool HasSession;
        public string Title = "Немає активного треку";
        public string Artist = "Spotify або браузер";
        public string SourceApp = "MEDIA";
        public bool IsPlaying;
        public double PositionSec;
        public double DurationSec;
        public DateTime SnapshotUtc = DateTime.UtcNow;
        public byte[] ThumbBytes;
        public string TrackKey = "";
    }

    internal static class Win32
    {
        public const int WS_EX_LAYERED = 0x00080000;
        public const int WS_EX_TOOLWINDOW = 0x00000080;
        public const int WS_EX_TOPMOST = 0x00000008;
        public const int WS_EX_NOACTIVATE = 0x08000000;

        public const int WM_HOTKEY = 0x0312;
        public const int WM_ACTIVATE = 0x0006;
        public const int WA_INACTIVE = 0;

        public const uint MOD_ALT = 0x0001;
        public const uint VK_S = 0x53;

        public static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);
        public const uint SWP_NOSIZE = 0x0001;
        public const uint SWP_NOMOVE = 0x0002;
        public const uint SWP_NOZORDER = 0x0004;
        public const uint SWP_NOACTIVATE = 0x0010;
        public const uint SWP_SHOWWINDOW = 0x0040;

        public const byte AC_SRC_OVER = 0x00;
        public const byte AC_SRC_ALPHA = 0x01;
        public const int ULW_ALPHA = 0x00000002;

        public const byte VK_MEDIA_NEXT_TRACK = 0xB0;
        public const byte VK_MEDIA_PREV_TRACK = 0xB1;
        public const byte VK_MEDIA_PLAY_PAUSE = 0xB3;
        public const uint KEYEVENTF_KEYUP = 0x0002;

        [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
        [StructLayout(LayoutKind.Sequential)] public struct SIZE { public int cx; public int cy; }
        [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }

        [StructLayout(LayoutKind.Sequential, Pack = 1)]
        public struct BLENDFUNCTION
        {
            public byte BlendOp;
            public byte BlendFlags;
            public byte SourceConstantAlpha;
            public byte AlphaFormat;
        }

        [StructLayout(LayoutKind.Sequential)]
        public struct FILETIME { public uint dwLowDateTime; public uint dwHighDateTime; }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
        public struct MEMORYSTATUSEX
        {
            public uint dwLength;
            public uint dwMemoryLoad;
            public ulong ullTotalPhys;
            public ulong ullAvailPhys;
            public ulong ullTotalPageFile;
            public ulong ullAvailPageFile;
            public ulong ullTotalVirtual;
            public ulong ullAvailVirtual;
            public ulong ullAvailExtendedVirtual;
        }

        [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);
        [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);
        [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr hWnd, int id);
        [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll", CharSet = CharSet.Auto)] public static extern uint RegisterWindowMessage(string lpString);
        [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr hWnd, int nIndex);
        [DllImport("user32.dll")] public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
        [DllImport("user32.dll")] public static extern IntPtr FindWindowEx(IntPtr hwndParent, IntPtr hwndChildAfter, string lpszClass, string lpszWindow);
        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextLength(IntPtr hWnd);
        [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out int pvAttribute, int cbAttribute);
        [DllImport("user32.dll")] public static extern bool LockWorkStation();

        public const int WH_MOUSE_LL = 14;
        public const int WM_LBUTTONDOWN = 0x0201;
        public const int WM_RBUTTONDOWN = 0x0204;
        public const int WM_MBUTTONDOWN = 0x0207;

        [StructLayout(LayoutKind.Sequential)]
        public struct MSLLHOOKSTRUCT
        {
            public POINT pt;
            public uint mouseData;
            public uint flags;
            public uint time;
            public IntPtr dwExtraInfo;
        }

        public delegate IntPtr LowLevelMouseProc(int nCode, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll", SetLastError = true)] public static extern IntPtr SetWindowsHookEx(int idHook, LowLevelMouseProc lpfn, IntPtr hMod, uint dwThreadId);
        [DllImport("user32.dll", SetLastError = true)] public static extern bool UnhookWindowsHookEx(IntPtr hhk);
        [DllImport("user32.dll")] public static extern IntPtr CallNextHookEx(IntPtr hhk, int nCode, IntPtr wParam, IntPtr lParam);
        [DllImport("kernel32.dll", CharSet = CharSet.Auto)] public static extern IntPtr GetModuleHandle(string lpModuleName);

        public static bool IsCleanDesktopVisibleNow(IntPtr ignore1, IntPtr ignore2)
        {
            IntPtr progman = FindWindow("Progman", null);
            bool blocked = false;
            StringBuilder sb = new StringBuilder(128);
            Rectangle mon = Screen.PrimaryScreen.Bounds;
            EnumWindows(delegate(IntPtr h, IntPtr l)
            {
                if (h == progman) return false;
                if (h == ignore1 || h == ignore2) return true;
                if (!IsWindowVisible(h) || IsIconic(h)) return true;
                int cloaked = 0;
                if (DwmGetWindowAttribute(h, 14, out cloaked, 4) == 0 && cloaked != 0) return true;
                int ex = GetWindowLong(h, -20);
                if ((ex & WS_EX_TOOLWINDOW) != 0 || (ex & WS_EX_NOACTIVATE) != 0) return true;
                sb.Length = 0;
                GetClassName(h, sb, 128);
                string cls = sb.ToString();
                if (cls == "Progman" || cls == "WorkerW" || cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd" ||
                    cls == "Windows.UI.Core.CoreWindow" || cls == "XamlExplorerHostIslandWindow") return true;
                if (GetWindowTextLength(h) == 0) return true;
                RECT r;
                if (!GetWindowRect(h, out r)) return true;
                if ((r.Right - r.Left) < 180 || (r.Bottom - r.Top) < 140) return true;
                if (r.Right <= 20 || r.Bottom <= 20 || r.Left >= mon.Width - 20 || r.Top >= mon.Height - 40) return true;
                blocked = true;
                return false;
            }, IntPtr.Zero);
            return !blocked;
        }

        [DllImport("shell32.dll")]
        public static extern int SHQueryUserNotificationState(out int pquns);

        [DllImport("kernel32.dll", SetLastError = true)]
        public static extern bool GetSystemTimes(out FILETIME idle, out FILETIME kernel, out FILETIME user);

        [DllImport("kernel32.dll", CharSet = CharSet.Auto, SetLastError = true)]
        public static extern bool GlobalMemoryStatusEx(ref MEMORYSTATUSEX lpBuffer);

        [DllImport("user32.dll", ExactSpelling = true, SetLastError = true)]
        public static extern bool UpdateLayeredWindow(IntPtr hwnd, IntPtr hdcDst, ref POINT pptDst, ref SIZE psize,
            IntPtr hdcSrc, ref POINT pptSrc, int crKey, ref BLENDFUNCTION pblend, int dwFlags);

        [DllImport("user32.dll", ExactSpelling = true)] public static extern IntPtr GetDC(IntPtr hWnd);
        [DllImport("user32.dll", ExactSpelling = true)] public static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);
        [DllImport("gdi32.dll", ExactSpelling = true)] public static extern IntPtr CreateCompatibleDC(IntPtr hDC);
        [DllImport("gdi32.dll", ExactSpelling = true)] public static extern bool DeleteDC(IntPtr hdc);
        [DllImport("gdi32.dll", ExactSpelling = true)] public static extern IntPtr SelectObject(IntPtr hDC, IntPtr hObject);
        [DllImport("gdi32.dll", ExactSpelling = true)] public static extern bool DeleteObject(IntPtr hObject);

        public static void SendMediaKey(byte vk)
        {
            keybd_event(vk, 0, 0, UIntPtr.Zero);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
        }

        // Returns TRUE during fullscreen games (D3D/OpenGL/borderless) or fullscreen video (YouTube/Twitch/VLC)
        public static bool IsFullscreenGameOrVideoActive(IntPtr ignore1, IntPtr ignore2)
        {
            try
            {
                int quns = 0;
                if (SHQueryUserNotificationState(out quns) == 0)
                {
                    // 2 = QUNS_BUSY, 3 = QUNS_RUNNING_D3D_FULL_SCREEN, 4 = QUNS_PRESENTATION_MODE
                    if (quns == 2 || quns == 3 || quns == 4) return true;
                }

                IntPtr fg = GetForegroundWindow();
                if (fg == IntPtr.Zero || fg == ignore1 || fg == ignore2) return false;

                StringBuilder sb = new StringBuilder(128);
                GetClassName(fg, sb, 128);
                string cls = sb.ToString();
                if (cls == "Progman" || cls == "WorkerW" || cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd")
                    return false;

                RECT r;
                if (!GetWindowRect(fg, out r)) return false;
                Rectangle mon = Screen.PrimaryScreen.Bounds;
                // A normal maximized window stops at WorkingArea.Bottom (above taskbar);
                // Fullscreen video / borderless game covers the ENTIRE monitor including taskbar!
                if (r.Left <= mon.Left + 2 && r.Top <= mon.Top + 2 &&
                    r.Right >= mon.Right - 2 && r.Bottom >= mon.Bottom - 2)
                {
                    return true;
                }
            }
            catch { }
            return false;
        }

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
    }

    // Native CoreAudio Master Volume Control (COM IAudioEndpointVolume)
    internal static class CoreAudioVolume
    {
        [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
        private class MMDeviceEnumeratorComObject { }

        [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDeviceEnumerator
        {
            int NotImpl1();
            [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice ppDevice);
        }

        [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDevice
        {
            [PreserveSig] int Activate(ref Guid iid, int dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
        }

        [ComImport, Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioEndpointVolume
        {
            int NotImpl1();
            int NotImpl2();
            int NotImpl3();
            int NotImpl4();
            [PreserveSig] int SetMasterVolumeLevelScalar(float fLevel, ref Guid pguidEventContext);
            int NotImpl6();
            [PreserveSig] int GetMasterVolumeLevelScalar(out float pfLevel);
            int NotImpl8();
            int NotImpl9();
            int NotImpl10();
            [PreserveSig] int SetMute([MarshalAs(UnmanagedType.Bool)] bool bMute, ref Guid pguidEventContext);
            [PreserveSig] int GetMute(out bool pbMute);
        }

        private static void WithEndpoint(Action<IAudioEndpointVolume> action)
        {
            IMMDeviceEnumerator en = null;
            IMMDevice dev = null;
            object volObj = null;
            try
            {
                en = (IMMDeviceEnumerator)(new MMDeviceEnumeratorComObject());
                if (en.GetDefaultAudioEndpoint(0 /* eRender */, 1 /* eMultimedia */, out dev) != 0 || dev == null) return;
                Guid iid = new Guid("5CDF2C82-841E-4546-9722-0CF74078229A");
                if (dev.Activate(ref iid, 23 /* CLSCTX_ALL */, IntPtr.Zero, out volObj) != 0 || volObj == null) return;
                action((IAudioEndpointVolume)volObj);
            }
            catch { }
            finally
            {
                if (volObj != null) try { Marshal.FinalReleaseComObject(volObj); } catch { }
                if (dev != null) try { Marshal.FinalReleaseComObject(dev); } catch { }
                if (en != null) try { Marshal.FinalReleaseComObject(en); } catch { }
            }
        }

        public static void GetVolume(out int pct, out bool muted)
        {
            int p = 50;
            bool m = false;
            WithEndpoint(delegate(IAudioEndpointVolume v)
            {
                float f;
                if (v.GetMasterVolumeLevelScalar(out f) == 0) p = Math.Max(0, Math.Min(100, (int)Math.Round(f * 100f)));
                bool bm;
                if (v.GetMute(out bm) == 0) m = bm;
            });
            pct = p;
            muted = m;
        }

        public static void SetVolume(int pct)
        {
            float f = Math.Max(0f, Math.Min(1f, pct / 100f));
            WithEndpoint(delegate(IAudioEndpointVolume v)
            {
                Guid ctx = Guid.Empty;
                v.SetMasterVolumeLevelScalar(f, ref ctx);
                if (pct > 0) v.SetMute(false, ref ctx);
            });
        }

        public static void ToggleMute()
        {
            WithEndpoint(delegate(IAudioEndpointVolume v)
            {
                bool bm;
                if (v.GetMute(out bm) == 0)
                {
                    Guid ctx = Guid.Empty;
                    v.SetMute(!bm, ref ctx);
                }
            });
        }
    }

    // Native Laptop Brightness via WMI (zero external dependencies)
    internal static class LaptopBrightness
    {
        public static int GetBrightness()
        {
            try
            {
                using (ManagementObjectSearcher s = new ManagementObjectSearcher("root\\WMI", "SELECT CurrentBrightness FROM WmiMonitorBrightness"))
                {
                    foreach (ManagementObject mo in s.Get())
                    {
                        return Convert.ToInt32(mo["CurrentBrightness"]);
                    }
                }
            }
            catch { }
            return 75;
        }

        public static void SetBrightness(int pct)
        {
            byte val = (byte)Math.Max(0, Math.Min(100, pct));
            try
            {
                using (ManagementObjectSearcher s = new ManagementObjectSearcher("root\\WMI", "SELECT * FROM WmiMonitorBrightnessMethods"))
                {
                    foreach (ManagementObject mo in s.Get())
                    {
                        mo.InvokeMethod("WmiSetBrightness", new object[] { (uint)1, val });
                    }
                }
            }
            catch { }
        }
    }

    // Lightweight System Telemetry (CPU, RAM, Battery)
    internal class SystemTelemetry
    {
        private ulong _prevIdle, _prevKernel, _prevUser;
        private bool _hasPrev;

        public int CpuPct;
        public int RamPct;
        public int BatPct;
        public bool BatCharging;

        private static ulong ToU64(Win32.FILETIME ft)
        {
            return ((ulong)ft.dwHighDateTime << 32) | ft.dwLowDateTime;
        }

        public void Sample()
        {
            try
            {
                Win32.FILETIME id, ke, us;
                if (Win32.GetSystemTimes(out id, out ke, out us))
                {
                    ulong cIdle = ToU64(id);
                    ulong cKernel = ToU64(ke);
                    ulong cUser = ToU64(us);
                    if (_hasPrev)
                    {
                        ulong dIdle = cIdle - _prevIdle;
                        ulong dTotal = (cKernel - _prevKernel) + (cUser - _prevUser);
                        if (dTotal > 0)
                        {
                            double busy = (double)(dTotal - dIdle) / dTotal;
                            CpuPct = Math.Max(0, Math.Min(100, (int)Math.Round(busy * 100.0)));
                        }
                    }
                    _prevIdle = cIdle;
                    _prevKernel = cKernel;
                    _prevUser = cUser;
                    _hasPrev = true;
                }
            }
            catch { }

            try
            {
                Win32.MEMORYSTATUSEX mem = new Win32.MEMORYSTATUSEX();
                mem.dwLength = (uint)Marshal.SizeOf(mem);
                if (Win32.GlobalMemoryStatusEx(ref mem))
                    RamPct = (int)mem.dwMemoryLoad;
            }
            catch { }

            try
            {
                PowerStatus ps = SystemInformation.PowerStatus;
                BatPct = Math.Max(0, Math.Min(100, (int)Math.Round(ps.BatteryLifePercent * 100f)));
                BatCharging = (ps.PowerLineStatus == PowerLineStatus.Online);
            }
            catch { }
        }
    }

    // Native WinRT SMTC Media Bridge
    internal class DashSmtcBridge
    {
        private GlobalSystemMediaTransportControlsSessionManager _manager;
        private string _lastKey = "";
        private byte[] _lastThumb = null;

        private static T WaitOp<T>(IAsyncOperation<T> op, int timeoutMs)
        {
            if (op == null) return default(T);
            if (op.Status == AsyncStatus.Completed) return op.GetResults();
            using (ManualResetEvent ev = new ManualResetEvent(false))
            {
                op.Completed = delegate { try { ev.Set(); } catch { } };
                if (op.Status == AsyncStatus.Completed) return op.GetResults();
                if (!ev.WaitOne(timeoutMs)) return default(T);
                if (op.Status == AsyncStatus.Completed) return op.GetResults();
                return default(T);
            }
        }

        private GlobalSystemMediaTransportControlsSession GetSession()
        {
            if (_manager == null)
            {
                try { _manager = WaitOp(GlobalSystemMediaTransportControlsSessionManager.RequestAsync(), 1500); } catch { }
            }
            if (_manager == null) return null;
            try
            {
                GlobalSystemMediaTransportControlsSession s = _manager.GetCurrentSession();
                if (s != null) return s;
                var all = _manager.GetSessions();
                if (all != null && all.Count > 0) return all[0];
            }
            catch { }
            return null;
        }

        public DashMediaSnap Poll()
        {
            DashMediaSnap snap = new DashMediaSnap();
            try
            {
                GlobalSystemMediaTransportControlsSession s = GetSession();
                if (s == null) return snap;

                snap.HasSession = true;
                snap.SourceApp = FormatApp(s.SourceAppUserModelId);
                GlobalSystemMediaTransportControlsSessionPlaybackInfo pb = s.GetPlaybackInfo();
                if (pb != null) snap.IsPlaying = (pb.PlaybackStatus == GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing);

                GlobalSystemMediaTransportControlsSessionTimelineProperties tl = s.GetTimelineProperties();
                if (tl != null)
                {
                    snap.DurationSec = Math.Max(0, (tl.EndTime - tl.StartTime).TotalSeconds);
                    snap.PositionSec = Math.Max(0, (tl.Position - tl.StartTime).TotalSeconds);
                }

                GlobalSystemMediaTransportControlsSessionMediaProperties mp = WaitOp(s.TryGetMediaPropertiesAsync(), 1000);
                if (mp != null)
                {
                    string t = (mp.Title ?? "").Trim();
                    string a = (mp.Artist ?? "").Trim();
                    if (string.IsNullOrEmpty(a)) a = (mp.AlbumArtist ?? "").Trim();
                    if (string.IsNullOrEmpty(a)) a = snap.SourceApp;
                    if (string.IsNullOrEmpty(t)) t = "Без назви";
                    snap.Title = t;
                    snap.Artist = a;
                    snap.TrackKey = t + "|" + a + "|" + snap.SourceApp;

                    if (snap.TrackKey == _lastKey && _lastThumb != null)
                    {
                        snap.ThumbBytes = _lastThumb;
                    }
                    else
                    {
                        _lastKey = snap.TrackKey;
                        _lastThumb = ReadThumb(mp.Thumbnail);
                        snap.ThumbBytes = _lastThumb;
                    }
                }
            }
            catch { }
            return snap;
        }

        private static byte[] ReadThumb(IRandomAccessStreamReference r)
        {
            if (r == null) return null;
            try
            {
                using (IRandomAccessStreamWithContentType st = WaitOp(r.OpenReadAsync(), 1000))
                {
                    if (st == null || st.Size == 0 || st.Size > 8 * 1024 * 1024) return null;
                    uint len = (uint)st.Size;
                    using (DataReader dr = new DataReader(st.GetInputStreamAt(0)))
                    {
                        uint n = WaitOp(dr.LoadAsync(len), 1000);
                        if (n == 0) return null;
                        byte[] b = new byte[n];
                        dr.ReadBytes(b);
                        return b;
                    }
                }
            }
            catch { return null; }
        }

        private static string FormatApp(string id)
        {
            if (string.IsNullOrEmpty(id)) return "MEDIA";
            string l = id.ToLowerInvariant();
            if (l.Contains("spotify")) return "SPOTIFY";
            if (l.Contains("chrome")) return "CHROME";
            if (l.Contains("edge")) return "EDGE";
            if (l.Contains("firefox")) return "FIREFOX";
            if (l.Contains("telegram") || l.Contains("ayugram")) return "TELEGRAM";
            return "MEDIA";
        }

        public void TogglePlay() { try { var s = GetSession(); if (s != null) { WaitOp(s.TryTogglePlayPauseAsync(), 600); return; } } catch { } Win32.SendMediaKey(Win32.VK_MEDIA_PLAY_PAUSE); }
        public void Next() { try { var s = GetSession(); if (s != null) { WaitOp(s.TrySkipNextAsync(), 600); return; } } catch { } Win32.SendMediaKey(Win32.VK_MEDIA_NEXT_TRACK); }
        public void Prev() { try { var s = GetSession(); if (s != null) { WaitOp(s.TrySkipPreviousAsync(), 600); return; } } catch { } Win32.SendMediaKey(Win32.VK_MEDIA_PREV_TRACK); }
    }

    // Invisible top-right corner hot-zone (0 visual clutter, auto-disabled in fullscreen games & videos!)
    public class CornerHotZoneForm : Form
    {
        private readonly DashboardForm _dash;
        private readonly System.Windows.Forms.Timer _dwell;
        private Bitmap _hitBmp;

        public CornerHotZoneForm(DashboardForm dash)
        {
            _dash = dash;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = true;

            Rectangle screen = Screen.PrimaryScreen.Bounds;
            // Slim 10x10 physical corner pocket at very top-right so clicking maximized window 'X' button doesn't misfire!
            int w = 18;
            int h = 14;
            Bounds = new Rectangle(screen.Right - w, 0, w, h);

            _hitBmp = new Bitmap(w, h, PixelFormat.Format32bppPArgb);
            using (Graphics g = Graphics.FromImage(_hitBmp))
            using (SolidBrush b = new SolidBrush(Color.FromArgb(1, 0, 0, 0)))
                g.FillRectangle(b, 0, 0, w, h);

            _dwell = new System.Windows.Forms.Timer { Interval = 180 };
            _dwell.Tick += delegate
            {
                _dwell.Stop();
                if (_dash.IsDashOpen) return;
                if (!Bounds.Contains(Cursor.Position)) return;
                if (Control.MouseButtons != MouseButtons.None) return;
                if (Win32.IsFullscreenGameOrVideoActive(_dash.Handle, Handle)) return;
                _dash.SlideOpen();
            };

            MouseEnter += delegate
            {
                if (!_dash.IsDashOpen && Control.MouseButtons == MouseButtons.None)
                    _dwell.Start();
            };
            MouseLeave += delegate { _dwell.Stop(); };
            MouseDown += delegate { _dwell.Stop(); };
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
            Win32.SetLayeredBitmap(Handle, _hitBmp, Left, Top);
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            if (_hitBmp != null) { _hitBmp.Dispose(); _hitBmp = null; }
            base.OnFormClosed(e);
        }
    }

    // Main Liquid Glass Top-Right Control Center Dashboard
    public class DashboardForm : Form
    {
        private const int HOTKEY_ID = 9077;
        private const string RUN_REG_KEY = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string RUN_VALUE_NAME = "AetherDashboard";

        private readonly uint _toggleMsg;
        private readonly string _cfgPath;
        private readonly DashSmtcBridge _smtc = new DashSmtcBridge();
        private readonly SystemTelemetry _sys = new SystemTelemetry();
        private readonly DashTheme[] _themes;
        private DashboardConfig _cfg = new DashboardConfig();

        private CornerHotZoneForm _hotZone;
        private NotifyIcon _tray;

        private float _dpi = 2.0f;
        private int _pad;
        private int _cardW;
        private int _cardH;
        private int _openX;
        private int _closedX;
        private int _topY;

        private bool _isOpen = false;
        private bool _isAnimating = false;
        private bool _animOpening = false;
        private Stopwatch _animClock;
        private System.Windows.Forms.Timer _animTimer;
        private System.Windows.Forms.Timer _liveTimer;
        private System.Windows.Forms.Timer _weatherTimer;

        private Bitmap _backBuffer;
        private Bitmap _coverBmp;
        private Color _coverAccent = Color.FromArgb(140, 195, 255);
        private DashMediaSnap _media = new DashMediaSnap();

        private int _volPct = 50;
        private bool _volMuted = false;
        private int _brightPct = 75;
        private string _weatherText = "Завантаження...";
        private DateTime _lastBrightWrite = DateTime.MinValue;
        private bool _pollBusy = false;
        private float _eqPhase = 0f;

        // Interactive hitboxes
        private Rectangle _rPrev, _rPlay, _rNext;
        private Rectangle _rVolIcon, _rVolTrack, _rBrightTrack;
        private Rectangle[] _rActions = new Rectangle[4];
        private Rectangle[] _rThemes = new Rectangle[6];
        private int _hoverId = 0; // 1=prev,2=play,3=next, 4=volIcon, 10..13=actions, 20..25=themes
        private int _dragSlider = 0; // 1=vol, 2=bright

        private FileSystemWatcher _weCfgWatcher;
        private System.Windows.Forms.Timer _wpSyncDebounce;
        private System.Windows.Forms.Timer _wePollTimer;
        private DateTime _lastWeCfgWriteUtc = DateTime.MinValue;
        private string _lastSyncedWallpaperFile = "";

        // Active ONLY while dashboard is open so clicking outside closes 100% reliably even if Windows blocks SetForegroundWindow!
        private Win32.LowLevelMouseProc _mouseHookProc;
        private IntPtr _mouseHook = IntPtr.Zero;

        public bool IsDashOpen { get { return _isOpen; } }

        public DashboardForm(uint toggleMsg)
        {
            _toggleMsg = toggleMsg;
            _cfgPath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "dashboard_config.json");
            _themes = BuildThemes();
            LoadConfig();

            using (Graphics g = Graphics.FromHwnd(IntPtr.Zero))
                _dpi = g.DpiX / 96.0f;

            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = true;
            Text = "Aether Control Center";

            _pad = S(16);
            _cardW = S(374);
            _cardH = S(550);
            int totalW = _cardW + _pad * 2;
            int totalH = _cardH + _pad * 2;

            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            _openX = wa.Right - _cardW - _pad - S(14);
            _closedX = Screen.PrimaryScreen.Bounds.Right + S(12);
            _topY = wa.Top + S(12) - _pad;
            Bounds = new Rectangle(_closedX, _topY, totalW, totalH);

            SetupTray();

            _animTimer = new System.Windows.Forms.Timer { Interval = 7 };
            _animTimer.Tick += OnAnimTick;

            _liveTimer = new System.Windows.Forms.Timer { Interval = 950 };
            _liveTimer.Tick += delegate
            {
                if (_isOpen && !_isAnimating) RefreshLiveDataAsync();
            };

            _weatherTimer = new System.Windows.Forms.Timer { Interval = 20 * 60 * 1000 };
            _weatherTimer.Tick += delegate { FetchWeatherAsync(); };

            MouseMove += OnDashMouseMove;
            MouseDown += OnDashMouseDown;
            MouseUp += OnDashMouseUp;
            MouseLeave += delegate
            {
                if (_dragSlider == 0 && _hoverId != 0)
                {
                    _hoverId = 0;
                    if (_isOpen && !_isAnimating) RenderDashboard(_openX);
                }
            };
            KeyDown += delegate(object s, KeyEventArgs e)
            {
                if (e.KeyCode == Keys.Escape && _isOpen) SlideClose();
            };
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

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Win32.RegisterHotKey(Handle, HOTKEY_ID, Win32.MOD_ALT, Win32.VK_S);
        }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            Win32.ShowWindow(Handle, 0 /* SW_HIDE */);
            _hotZone = new CornerHotZoneForm(this);
            _hotZone.Show();
            _sys.Sample();
            FetchWeatherAsync();
            _weatherTimer.Start();
            SetupWallpaperSyncWatchers();
            SyncAdaptiveThemeFromWallpaperAsync();
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            RemoveOutsideClickHook();
            if (IsHandleCreated) Win32.UnregisterHotKey(Handle, HOTKEY_ID);
            if (_animTimer != null) _animTimer.Stop();
            if (_liveTimer != null) _liveTimer.Stop();
            if (_weatherTimer != null) _weatherTimer.Stop();
            if (_wpSyncDebounce != null) _wpSyncDebounce.Stop();
            if (_wePollTimer != null) _wePollTimer.Stop();
            if (_weCfgWatcher != null) _weCfgWatcher.Dispose();
            if (_hotZone != null) _hotZone.Close();
            if (_tray != null) { _tray.Visible = false; _tray.Dispose(); }
            if (_backBuffer != null) { _backBuffer.Dispose(); _backBuffer = null; }
            if (_coverBmp != null) { _coverBmp.Dispose(); _coverBmp = null; }
            base.OnFormClosed(e);
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == Win32.WM_HOTKEY && m.WParam.ToInt64() == HOTKEY_ID)
            {
                ToggleOpen();
                return;
            }
            if (_toggleMsg != 0 && (uint)m.Msg == _toggleMsg)
            {
                ToggleOpen();
                return;
            }
            if (m.Msg == Win32.WM_ACTIVATE && ((int)m.WParam & 0xFFFF) == Win32.WA_INACTIVE)
            {
                if (_isOpen && !_isAnimating && _dragSlider == 0)
                    SlideClose();
            }
            base.WndProc(ref m);
        }

        private void SetupTray()
        {
            _tray = new NotifyIcon();
            _tray.Text = "Aether Control Center (Правий верхній кут / Alt + S)";
            _tray.Icon = MakeTrayIcon();
            _tray.Visible = true;
            _tray.MouseClick += delegate(object s, MouseEventArgs e)
            {
                if (e.Button == MouseButtons.Left) ToggleOpen();
            };

            ContextMenuStrip tm = new ContextMenuStrip();
            tm.Items.Add("Відкрити панель (Alt + S)", null, delegate { ToggleOpen(); });

            ToolStripMenuItem miThemes = new ToolStripMenuItem("Тема оформлення");
            for (int i = 0; i < _themes.Length; i++)
            {
                int idx = i;
                ToolStripMenuItem ti = new ToolStripMenuItem(_themes[i].Name);
                ti.Click += delegate { SelectTheme(idx); };
                miThemes.DropDownItems.Add(ti);
            }
            tm.Opening += delegate
            {
                for (int i = 0; i < miThemes.DropDownItems.Count; i++)
                    ((ToolStripMenuItem)miThemes.DropDownItems[i]).Checked = (_cfg.ThemeIndex == i);
            };
            tm.Items.Add(miThemes);

            ToolStripMenuItem miAuto = new ToolStripMenuItem("Автозапуск із Windows");
            miAuto.Click += delegate { SetStartupEnabled(!IsStartupEnabled()); };
            tm.Opening += delegate { miAuto.Checked = IsStartupEnabled(); };
            tm.Items.Add(miAuto);
            tm.Items.Add(new ToolStripSeparator());
            tm.Items.Add("Вийти з панелі", null, delegate { Application.Exit(); });
            _tray.ContextMenuStrip = tm;
        }

        private DashTheme CurrentTheme
        {
            get
            {
                int idx = Math.Max(0, Math.Min(_themes.Length - 1, _cfg.ThemeIndex));
                return _themes[idx];
            }
        }

        private void SelectTheme(int idx)
        {
            _cfg.ThemeIndex = Math.Max(0, Math.Min(_themes.Length - 1, idx));
            SaveConfig();
            if (_isOpen && !_isAnimating) RenderDashboard(_openX);
        }

        private void LoadConfig()
        {
            try
            {
                if (File.Exists(_cfgPath))
                {
                    JavaScriptSerializer ser = new JavaScriptSerializer();
                    DashboardConfig c = ser.Deserialize<DashboardConfig>(File.ReadAllText(_cfgPath));
                    if (c != null) { _cfg = c; return; }
                }
            }
            catch { }
            _cfg = new DashboardConfig();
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

        private static string FindWallpaperEngineDir()
        {
            try
            {
                using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(@"Software\WallpaperEngine", false))
                {
                    if (rk != null)
                    {
                        string inst = rk.GetValue("installDirectory") as string;
                        if (!string.IsNullOrEmpty(inst) && Directory.Exists(inst)) return inst;
                    }
                }
            }
            catch { }

            try
            {
                using (RegistryKey rk = Registry.CurrentUser.OpenSubKey(@"Software\Valve\Steam", false))
                {
                    if (rk != null)
                    {
                        string sp = rk.GetValue("SteamPath") as string;
                        if (!string.IsNullOrEmpty(sp))
                        {
                            string cand = Path.Combine(sp.Replace('/', '\\'), @"steamapps\common\wallpaper_engine");
                            if (Directory.Exists(cand)) return cand;
                        }
                    }
                }
            }
            catch { }

            string defDir = @"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine";
            return Directory.Exists(defDir) ? defDir : null;
        }

        private void SetupWallpaperSyncWatchers()
        {
            string weDir = FindWallpaperEngineDir();
            string weCfg = !string.IsNullOrEmpty(weDir) ? Path.Combine(weDir, "config.json") : null;
            try { if (!string.IsNullOrEmpty(weCfg) && File.Exists(weCfg)) _lastWeCfgWriteUtc = File.GetLastWriteTimeUtc(weCfg); } catch { }

            _wpSyncDebounce = new System.Windows.Forms.Timer { Interval = 650 };
            _wpSyncDebounce.Tick += delegate
            {
                _wpSyncDebounce.Stop();
                SyncAdaptiveThemeFromWallpaperAsync();
            };

            // Reliable lightweight 1.2s stat() check for config.json (catches atomic Rename/ReplaceFile 100% of the time!)
            _wePollTimer = new System.Windows.Forms.Timer { Interval = 1200 };
            _wePollTimer.Tick += delegate
            {
                try
                {
                    if (!string.IsNullOrEmpty(weCfg) && File.Exists(weCfg))
                    {
                        DateTime wt = File.GetLastWriteTimeUtc(weCfg);
                        if (wt != _lastWeCfgWriteUtc)
                        {
                            _lastWeCfgWriteUtc = wt;
                            _wpSyncDebounce.Stop();
                            _wpSyncDebounce.Start();
                        }
                    }
                }
                catch { }
            };
            _wePollTimer.Start();

            try
            {
                if (!string.IsNullOrEmpty(weDir) && Directory.Exists(weDir))
                {
                    _weCfgWatcher = new FileSystemWatcher(weDir, "config.json*");
                    _weCfgWatcher.NotifyFilter = NotifyFilters.LastWrite | NotifyFilters.Size | NotifyFilters.FileName;
                    FileSystemEventHandler h = delegate
                    {
                        if (IsHandleCreated) BeginInvoke(new Action(delegate { _wpSyncDebounce.Stop(); _wpSyncDebounce.Start(); }));
                    };
                    _weCfgWatcher.Changed += h;
                    _weCfgWatcher.Created += h;
                    _weCfgWatcher.Renamed += delegate
                    {
                        if (IsHandleCreated) BeginInvoke(new Action(delegate { _wpSyncDebounce.Stop(); _wpSyncDebounce.Start(); }));
                    };
                    _weCfgWatcher.EnableRaisingEvents = true;
                }
            }
            catch { }
        }

        private void SyncAdaptiveThemeFromWallpaperAsync()
        {
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    string activeFile = ReadActiveWallpaperFileFromConfig();
                    if (string.IsNullOrEmpty(activeFile)) return;

                    bool wallpaperChanged = !string.Equals(activeFile, _lastSyncedWallpaperFile, StringComparison.OrdinalIgnoreCase);
                    _lastSyncedWallpaperFile = activeFile;

                    using (Bitmap bmp = LoadBestWallpaperBitmap(activeFile))
                    {
                        if (bmp == null) return;

                        DashTheme adaptive = BuildAdaptiveThemeFromBitmap(bmp);
                        if (IsHandleCreated && !IsDisposed)
                        {
                            BeginInvoke(new Action(delegate
                            {
                                _themes[0] = adaptive;
                                if (_isOpen && !_isAnimating && _cfg.ThemeIndex == 0)
                                    RenderDashboard(_openX);
                            }));
                        }

                        if (wallpaperChanged)
                        {
                            SaveAndApplyLockScreenBitmap(bmp);
                        }
                    }
                }
                catch { }
            });
        }

        // Extracts the full-resolution 2K/4K/6K original PNG or JPEG directly from scene.pkg (or folder images)!
        private static Bitmap LoadBestWallpaperBitmap(string activeFile)
        {
            try
            {
                string dir = Path.GetDirectoryName(activeFile);

                // 1. If it's a scene.pkg (or scene.pkg exists in the folder), extract the largest embedded native PNG/JPEG texture!
                string pkgPath = activeFile.EndsWith(".pkg", StringComparison.OrdinalIgnoreCase)
                    ? activeFile
                    : (!string.IsNullOrEmpty(dir) ? Path.Combine(dir, "scene.pkg") : null);

                if (!string.IsNullOrEmpty(pkgPath) && File.Exists(pkgPath))
                {
                    Bitmap fromPkg = ExtractLargestImageFromPkg(pkgPath);
                    if (fromPkg != null) return fromPkg;
                }

                // 2. If activeFile itself is an image
                if (File.Exists(activeFile) && (activeFile.EndsWith(".jpg", StringComparison.OrdinalIgnoreCase) ||
                    activeFile.EndsWith(".jpeg", StringComparison.OrdinalIgnoreCase) ||
                    activeFile.EndsWith(".png", StringComparison.OrdinalIgnoreCase)))
                {
                    byte[] raw = File.ReadAllBytes(activeFile);
                    using (MemoryStream ms = new MemoryStream(raw))
                        return new Bitmap(new Bitmap(ms));
                }

                // 3. Largest .jpg / .png / .gif in the wallpaper directory
                if (!string.IsNullOrEmpty(dir) && Directory.Exists(dir))
                {
                    string bestImg = null;
                    long bestLen = -1;
                    foreach (string ext in new string[] { "*.jpg", "*.jpeg", "*.png" })
                    {
                        foreach (string f in Directory.GetFiles(dir, ext))
                        {
                            long len = new FileInfo(f).Length;
                            if (len > bestLen) { bestLen = len; bestImg = f; }
                        }
                    }
                    if (bestImg == null)
                    {
                        string gif = Path.Combine(dir, "preview.gif");
                        if (File.Exists(gif)) bestImg = gif;
                    }
                    if (bestImg != null)
                    {
                        byte[] raw = File.ReadAllBytes(bestImg);
                        using (MemoryStream ms = new MemoryStream(raw))
                            return new Bitmap(new Bitmap(ms));
                    }
                }
            }
            catch { }
            return null;
        }

        private static Bitmap ExtractLargestImageFromPkg(string pkgPath)
        {
            try
            {
                FileInfo fi = new FileInfo(pkgPath);
                if (fi.Length <= 64 || fi.Length > 180 * 1024 * 1024) return null;
                byte[] b = File.ReadAllBytes(pkgPath);

                int bestOffset = -1;
                int bestLength = 0;
                long bestPixels = 0;

                for (int i = 0; i < b.Length - 16; i++)
                {
                    // PNG signature: 89 50 4E 47 0D 0A 1A 0A
                    if (b[i] == 0x89 && b[i + 1] == 0x50 && b[i + 2] == 0x4E && b[i + 3] == 0x47 && b[i + 4] == 0x0D && b[i + 5] == 0x0A)
                    {
                        int declLen = (i >= 4) ? BitConverter.ToInt32(b, i - 4) : 0;
                        int len = 0;
                        if (declLen > 64 && i + declLen <= b.Length && b[i + declLen - 8] == 0x49 && b[i + declLen - 7] == 0x45)
                        {
                            len = declLen;
                        }
                        else
                        {
                            for (int j = i + 32; j < b.Length - 8; j++)
                            {
                                if (b[j] == 0x49 && b[j + 1] == 0x45 && b[j + 2] == 0x4E && b[j + 3] == 0x44 && b[j + 4] == 0xAE)
                                {
                                    len = (j + 8) - i;
                                    break;
                                }
                            }
                        }
                        if (len > 4096)
                        {
                            // Read PNG IHDR width & height directly in big-endian at i+16..i+23 (zero GDI decode needed during scan!)
                            int w = (b[i + 16] << 24) | (b[i + 17] << 16) | (b[i + 18] << 8) | b[i + 19];
                            int h = (b[i + 20] << 24) | (b[i + 21] << 16) | (b[i + 22] << 8) | b[i + 23];
                            long px = (long)w * h;
                            if (w >= 400 && h >= 400 && px > bestPixels)
                            {
                                bestPixels = px;
                                bestOffset = i;
                                bestLength = len;
                            }
                            i += len - 1;
                        }
                    }
                    // JPEG signature: FF D8 FF (E0/E1/DB) inside TEXV container (4-byte length right at i-4)
                    else if (b[i] == 0xFF && b[i + 1] == 0xD8 && b[i + 2] == 0xFF && (b[i + 3] == 0xE0 || b[i + 3] == 0xE1 || b[i + 3] == 0xDB))
                    {
                        int declLen = (i >= 4) ? BitConverter.ToInt32(b, i - 4) : 0;
                        if (declLen > 4096 && i + declLen <= b.Length)
                        {
                            try
                            {
                                using (MemoryStream ms = new MemoryStream(b, i, declLen))
                                using (Bitmap probe = new Bitmap(ms))
                                {
                                    long px = (long)probe.Width * probe.Height;
                                    if (probe.Width >= 400 && probe.Height >= 400 && px > bestPixels)
                                    {
                                        bestPixels = px;
                                        bestOffset = i;
                                        bestLength = declLen;
                                    }
                                }
                                i += declLen - 1;
                            }
                            catch { }
                        }
                    }
                }

                if (bestOffset >= 0 && bestLength > 0)
                {
                    using (MemoryStream ms = new MemoryStream(b, bestOffset, bestLength))
                    using (Bitmap src = new Bitmap(ms))
                    {
                        return new Bitmap(src);
                    }
                }
            }
            catch { }
            return null;
        }

        private static void SaveAndApplyLockScreenBitmap(Bitmap bmp)
        {
            try
            {
                string lsDir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.MyPictures), "AetherLockScreen");
                Directory.CreateDirectory(lsDir);
                string outPath = Path.Combine(lsDir, "lockscreen_" + DateTime.Now.Ticks + ".jpg");

                // Render at exact physical monitor resolution (2880x1620) in 24bpp RGB cover-crop!
                Rectangle mon = Screen.PrimaryScreen.Bounds;
                int targetW = Math.Max(1920, mon.Width);
                int targetH = Math.Max(1080, mon.Height);

                using (Bitmap wide = new Bitmap(targetW, targetH, PixelFormat.Format24bppRgb))
                {
                    using (Graphics g = Graphics.FromImage(wide))
                    {
                        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        g.SmoothingMode = SmoothingMode.HighQuality;
                        double scale = Math.Max((double)targetW / bmp.Width, (double)targetH / bmp.Height);
                        int dw = (int)Math.Round(bmp.Width * scale);
                        int dh = (int)Math.Round(bmp.Height * scale);
                        int dx = (targetW - dw) / 2;
                        int dy = (targetH - dh) / 2;
                        g.DrawImage(bmp, new Rectangle(dx, dy, dw, dh));
                    }
                    wide.Save(outPath, ImageFormat.Jpeg);
                }

                try
                {
                    foreach (string old in Directory.GetFiles(lsDir, "lockscreen_*.jpg"))
                    {
                        if (!old.Equals(outPath, StringComparison.OrdinalIgnoreCase))
                            try { File.Delete(old); } catch { }
                    }
                }
                catch { }

                // WinRT LockScreen.SetImageFileAsync on STA thread
                Thread sta = new Thread(delegate()
                {
                    try
                    {
                        IAsyncOperation<StorageFile> fileOp = StorageFile.GetFileFromPathAsync(outPath);
                        StorageFile sf = WaitWinRtOp(fileOp, 5000);
                        if (sf != null)
                        {
                            IAsyncAction act = LockScreen.SetImageFileAsync(sf);
                            WaitWinRtAction(act, 6000);
                        }
                    }
                    catch { }
                });
                sta.SetApartmentState(ApartmentState.STA);
                sta.IsBackground = true;
                sta.Start();
                sta.Join(8000);
            }
            catch { }
        }

        private static T WaitWinRtOp<T>(IAsyncOperation<T> op, int timeoutMs)
        {
            if (op == null) return default(T);
            if (op.Status == AsyncStatus.Completed) return op.GetResults();
            using (ManualResetEvent ev = new ManualResetEvent(false))
            {
                op.Completed = delegate { try { ev.Set(); } catch { } };
                if (op.Status == AsyncStatus.Completed) return op.GetResults();
                if (!ev.WaitOne(timeoutMs)) return default(T);
                return (op.Status == AsyncStatus.Completed) ? op.GetResults() : default(T);
            }
        }

        private static void WaitWinRtAction(IAsyncAction act, int timeoutMs)
        {
            if (act == null || act.Status == AsyncStatus.Completed) return;
            using (ManualResetEvent ev = new ManualResetEvent(false))
            {
                act.Completed = delegate { try { ev.Set(); } catch { } };
                if (act.Status == AsyncStatus.Completed) return;
                ev.WaitOne(timeoutMs);
            }
        }

        private static string ReadActiveWallpaperFileFromConfig()
        {
            try
            {
                string weDir = FindWallpaperEngineDir();
                string weCfg = !string.IsNullOrEmpty(weDir) ? Path.Combine(weDir, "config.json") : null;
                if (!string.IsNullOrEmpty(weCfg) && File.Exists(weCfg))
                {
                    string raw = File.ReadAllText(weCfg, Encoding.UTF8);
                    int swIdx = raw.IndexOf("\"selectedwallpapers\"", StringComparison.OrdinalIgnoreCase);
                    int idx = raw.IndexOf("\"Monitor0\"", (swIdx >= 0) ? swIdx : 0, StringComparison.OrdinalIgnoreCase);
                    if (idx >= 0)
                    {
                        int fIdx = raw.IndexOf("\"file\"", idx, StringComparison.OrdinalIgnoreCase);
                        if (fIdx >= 0)
                        {
                            int colon = raw.IndexOf(':', fIdx + 6);
                            if (colon >= 0)
                            {
                                int s1 = raw.IndexOf('"', colon);
                                int s2 = (s1 >= 0) ? raw.IndexOf('"', s1 + 1) : -1;
                                if (s1 >= 0 && s2 > s1)
                                {
                                    return raw.Substring(s1 + 1, s2 - s1 - 1).Replace('/', '\\');
                                }
                            }
                        }
                    }
                }
            }
            catch { }
            return null;
        }

        private static DashTheme BuildAdaptiveThemeFromBitmap(Bitmap bmp)
        {
            long sumR = 0, sumG = 0, sumB = 0, cnt = 0;
            long accR = 0, accG = 0, accB = 0, accW = 0;
            int stepX = Math.Max(1, bmp.Width / 32);
            int stepY = Math.Max(1, bmp.Height / 20);

            for (int y = 0; y < bmp.Height; y += stepY)
            {
                for (int x = 0; x < bmp.Width; x += stepX)
                {
                    Color c = bmp.GetPixel(x, y);
                    sumR += c.R; sumG += c.G; sumB += c.B; cnt++;

                    int max = Math.Max(c.R, Math.Max(c.G, c.B));
                    int min = Math.Min(c.R, Math.Min(c.G, c.B));
                    int sat = max - min;
                    if (max > 18 && max < 252)
                    {
                        long w = 1 + ((long)sat * sat) / 140;
                        accR += c.R * w;
                        accG += c.G * w;
                        accB += c.B * w;
                        accW += w;
                    }
                }
            }

            int avgR = (cnt > 0) ? (int)(sumR / cnt) : 18;
            int avgG = (cnt > 0) ? (int)(sumG / cnt) : 20;
            int avgB = (cnt > 0) ? (int)(sumB / cnt) : 26;

            int ar = (accW > 0) ? (int)(accR / accW) : 200;
            int ag = (accW > 0) ? (int)(accG / accW) : 215;
            int ab = (accW > 0) ? (int)(accB / accW) : 235;

            // Boost dominant hue to vivid luminous accent while preserving true color saturation (e.g. crimson red stays red!)
            int aMax = Math.Max(1, Math.Max(ar, Math.Max(ag, ab)));
            double boost = Math.Min(3.2, 236.0 / aMax);
            int br = Math.Min(255, Math.Max(36, (int)Math.Round(ar * boost)));
            int bg = Math.Min(255, Math.Max(36, (int)Math.Round(ag * boost)));
            int bb = Math.Min(255, Math.Max(36, (int)Math.Round(ab * boost)));

            // Deep dark tinted Liquid Glass base derived from both average and accent hue
            int dR = Math.Max(10, Math.Min(38, (int)(avgR * 0.12 + br * 0.08) + 6));
            int dG = Math.Max(10, Math.Min(38, (int)(avgG * 0.12 + bg * 0.08) + 6));
            int dB = Math.Max(12, Math.Min(42, (int)(avgB * 0.12 + bb * 0.08) + 8));

            Color accent = Color.FromArgb(255, br, bg, bb);
            Color softLight = Color.FromArgb(255, Math.Min(255, br + 42), Math.Min(255, bg + 42), Math.Min(255, bb + 42));

            return new DashTheme
            {
                Name = "Авто (шпалери)",
                SwatchColor = accent,
                IsLiquidGlass = true,
                BgTop = Color.FromArgb(204, dR, dG, dB),
                BgBot = Color.FromArgb(224, Math.Max(6, dR - 5), Math.Max(6, dG - 5), Math.Max(8, dB - 5)),
                SubTop = Color.FromArgb(40, softLight.R, softLight.G, softLight.B),
                SubBot = Color.FromArgb(16, br, bg, bb),
                RimTop = Color.FromArgb(220, softLight.R, softLight.G, softLight.B),
                RimMid = Color.FromArgb(65, br, bg, bb),
                RimBot = Color.FromArgb(170, softLight.R, softLight.G, softLight.B),
                SubRim = Color.FromArgb(95, softLight.R, softLight.G, softLight.B),
                Accent1 = Color.FromArgb(230, br, bg, bb),
                Accent2 = Color.FromArgb(248, softLight.R, softLight.G, softLight.B),
                CpuCol = accent,
                RamCol = softLight,
                BatCol = Color.FromArgb(255, 142, 242, 188),
                TextMain = Color.White,
                TextSub = Color.FromArgb(215, Math.Min(255, (br + 460) / 3), Math.Min(255, (bg + 460) / 3), Math.Min(255, (bb + 460) / 3))
            };
        }

        private static DashTheme[] BuildThemes()
        {
            return new DashTheme[]
            {
                new DashTheme
                {
                    Name = "Авто (шпалери)",
                    SwatchColor = Color.FromArgb(255, 128, 224, 186),
                    IsLiquidGlass = true,
                    BgTop = Color.FromArgb(196, 15, 26, 24),
                    BgBot = Color.FromArgb(218, 10, 18, 16),
                    SubTop = Color.FromArgb(38, 200, 245, 225),
                    SubBot = Color.FromArgb(15, 128, 224, 186),
                    RimTop = Color.FromArgb(215, 220, 250, 238),
                    RimMid = Color.FromArgb(56, 128, 224, 186),
                    RimBot = Color.FromArgb(165, 200, 245, 225),
                    SubRim = Color.FromArgb(88, 210, 248, 232),
                    Accent1 = Color.FromArgb(225, 128, 224, 186),
                    Accent2 = Color.FromArgb(248, 220, 250, 238),
                    CpuCol = Color.FromArgb(255, 128, 224, 186),
                    RamCol = Color.FromArgb(255, 148, 212, 255),
                    BatCol = Color.FromArgb(255, 142, 242, 188),
                    TextMain = Color.White,
                    TextSub = Color.FromArgb(205, 210, 240, 228)
                },
                new DashTheme
                {
                    Name = "Liquid Glass",
                    SwatchColor = Color.FromArgb(255, 224, 240, 255),
                    IsLiquidGlass = true,
                    BgTop = Color.FromArgb(172, 16, 22, 34),
                    BgBot = Color.FromArgb(196, 10, 14, 24),
                    SubTop = Color.FromArgb(36, 255, 255, 255),
                    SubBot = Color.FromArgb(14, 210, 232, 255),
                    RimTop = Color.FromArgb(225, 255, 255, 255),
                    RimMid = Color.FromArgb(54, 215, 236, 255),
                    RimBot = Color.FromArgb(185, 255, 255, 255),
                    SubRim = Color.FromArgb(95, 255, 255, 255),
                    Accent1 = Color.FromArgb(205, 195, 232, 255),
                    Accent2 = Color.FromArgb(248, 255, 255, 255),
                    CpuCol = Color.FromArgb(255, 130, 215, 255),
                    RamCol = Color.FromArgb(255, 198, 160, 255),
                    BatCol = Color.FromArgb(255, 142, 242, 188),
                    TextMain = Color.White,
                    TextSub = Color.FromArgb(205, 224, 238, 255)
                },
                new DashTheme
                {
                    Name = "Aether Eclipse",
                    SwatchColor = Color.FromArgb(255, 245, 169, 66),
                    IsLiquidGlass = false,
                    BgTop = Color.FromArgb(236, 19, 14, 32),
                    BgBot = Color.FromArgb(244, 11, 8, 20),
                    SubTop = Color.FromArgb(34, 180, 142, 242),
                    SubBot = Color.FromArgb(14, 245, 169, 66),
                    RimTop = Color.FromArgb(175, 245, 169, 66),
                    RimMid = Color.FromArgb(55, 180, 142, 242),
                    RimBot = Color.FromArgb(125, 180, 142, 242),
                    SubRim = Color.FromArgb(65, 210, 185, 255),
                    Accent1 = Color.FromArgb(230, 180, 142, 242),
                    Accent2 = Color.FromArgb(248, 245, 169, 66),
                    CpuCol = Color.FromArgb(255, 245, 169, 66),
                    RamCol = Color.FromArgb(255, 180, 142, 242),
                    BatCol = Color.FromArgb(255, 166, 227, 161),
                    TextMain = Color.FromArgb(250, 246, 255),
                    TextSub = Color.FromArgb(196, 184, 224)
                },
                new DashTheme
                {
                    Name = "Misty Forest",
                    SwatchColor = Color.FromArgb(255, 110, 205, 152),
                    IsLiquidGlass = true,
                    BgTop = Color.FromArgb(210, 15, 28, 24),
                    BgBot = Color.FromArgb(228, 10, 19, 16),
                    SubTop = Color.FromArgb(36, 186, 240, 212),
                    SubBot = Color.FromArgb(14, 110, 185, 150),
                    RimTop = Color.FromArgb(190, 209, 250, 229),
                    RimMid = Color.FromArgb(52, 134, 239, 172),
                    RimBot = Color.FromArgb(140, 167, 243, 208),
                    SubRim = Color.FromArgb(72, 187, 247, 208),
                    Accent1 = Color.FromArgb(215, 110, 215, 165),
                    Accent2 = Color.FromArgb(245, 209, 250, 229),
                    CpuCol = Color.FromArgb(255, 134, 239, 172),
                    RamCol = Color.FromArgb(255, 125, 211, 252),
                    BatCol = Color.FromArgb(255, 253, 224, 71),
                    TextMain = Color.FromArgb(242, 252, 246),
                    TextSub = Color.FromArgb(182, 218, 200)
                },
                new DashTheme
                {
                    Name = "Catppuccin Mocha",
                    SwatchColor = Color.FromArgb(255, 203, 166, 247),
                    IsLiquidGlass = false,
                    BgTop = Color.FromArgb(238, 30, 30, 46),
                    BgBot = Color.FromArgb(245, 24, 24, 37),
                    SubTop = Color.FromArgb(46, 69, 71, 90),
                    SubBot = Color.FromArgb(28, 49, 50, 68),
                    RimTop = Color.FromArgb(170, 203, 166, 247),
                    RimMid = Color.FromArgb(55, 137, 180, 250),
                    RimBot = Color.FromArgb(140, 250, 179, 135),
                    SubRim = Color.FromArgb(68, 180, 190, 254),
                    Accent1 = Color.FromArgb(230, 203, 166, 247),
                    Accent2 = Color.FromArgb(245, 250, 179, 135),
                    CpuCol = Color.FromArgb(255, 137, 220, 235),
                    RamCol = Color.FromArgb(255, 203, 166, 247),
                    BatCol = Color.FromArgb(255, 166, 227, 161),
                    TextMain = Color.FromArgb(205, 214, 244),
                    TextSub = Color.FromArgb(166, 173, 200)
                },
                new DashTheme
                {
                    Name = "Tokyo Night",
                    SwatchColor = Color.FromArgb(255, 122, 162, 247),
                    IsLiquidGlass = false,
                    BgTop = Color.FromArgb(238, 20, 24, 39),
                    BgBot = Color.FromArgb(245, 15, 17, 28),
                    SubTop = Color.FromArgb(40, 65, 92, 160),
                    SubBot = Color.FromArgb(18, 36, 46, 82),
                    RimTop = Color.FromArgb(185, 125, 207, 255),
                    RimMid = Color.FromArgb(55, 122, 162, 247),
                    RimBot = Color.FromArgb(150, 187, 154, 247),
                    SubRim = Color.FromArgb(72, 122, 162, 247),
                    Accent1 = Color.FromArgb(230, 122, 162, 247),
                    Accent2 = Color.FromArgb(248, 125, 207, 255),
                    CpuCol = Color.FromArgb(255, 125, 207, 255),
                    RamCol = Color.FromArgb(255, 187, 154, 247),
                    BatCol = Color.FromArgb(255, 158, 206, 106),
                    TextMain = Color.FromArgb(215, 226, 255),
                    TextSub = Color.FromArgb(154, 165, 206)
                }
            };
        }

        private static Icon MakeTrayIcon()
        {
            using (Bitmap bmp = new Bitmap(32, 32, PixelFormat.Format32bppArgb))
            {
                using (Graphics g = Graphics.FromImage(bmp))
                {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    using (SolidBrush bg = new SolidBrush(Color.FromArgb(245, 22, 28, 40)))
                        g.FillEllipse(bg, 1, 1, 30, 30);
                    using (Pen rim = new Pen(Color.FromArgb(240, 220, 240, 255), 2.2f))
                        g.DrawEllipse(rim, 3, 3, 26, 26);
                    using (SolidBrush dot = new SolidBrush(Color.FromArgb(255, 255, 255, 255)))
                    {
                        g.FillEllipse(dot, 9, 10, 6, 6);
                        g.FillEllipse(dot, 17, 10, 6, 6);
                        g.FillEllipse(dot, 9, 17, 6, 6);
                        g.FillEllipse(dot, 17, 17, 6, 6);
                    }
                }
                return Icon.FromHandle(bmp.GetHicon());
            }
        }

        public void ToggleOpen()
        {
            if (_isOpen) SlideClose();
            else SlideOpen();
        }

        private void InstallOutsideClickHook()
        {
            if (_mouseHook != IntPtr.Zero) return;
            try
            {
                if (_mouseHookProc == null)
                    _mouseHookProc = new Win32.LowLevelMouseProc(OnLowLevelMouse);
                using (Process cur = Process.GetCurrentProcess())
                using (ProcessModule mod = cur.MainModule)
                {
                    _mouseHook = Win32.SetWindowsHookEx(Win32.WH_MOUSE_LL, _mouseHookProc, Win32.GetModuleHandle(mod.ModuleName), 0);
                }
            }
            catch { }
        }

        private void RemoveOutsideClickHook()
        {
            if (_mouseHook != IntPtr.Zero)
            {
                try { Win32.UnhookWindowsHookEx(_mouseHook); } catch { }
                _mouseHook = IntPtr.Zero;
            }
        }

        private IntPtr OnLowLevelMouse(int nCode, IntPtr wParam, IntPtr lParam)
        {
            if (nCode >= 0 && _isOpen && _dragSlider == 0)
            {
                int msg = wParam.ToInt32();
                if (msg == Win32.WM_LBUTTONDOWN || msg == Win32.WM_RBUTTONDOWN || msg == Win32.WM_MBUTTONDOWN)
                {
                    try
                    {
                        Win32.MSLLHOOKSTRUCT info = (Win32.MSLLHOOKSTRUCT)Marshal.PtrToStructure(lParam, typeof(Win32.MSLLHOOKSTRUCT));
                        Rectangle visibleCard = new Rectangle(_openX + _pad, _topY + _pad, _cardW, _cardH);
                        if (!visibleCard.Contains(info.pt.X, info.pt.Y))
                        {
                            if (IsHandleCreated && !IsDisposed)
                            {
                                BeginInvoke(new Action(delegate
                                {
                                    if (_isOpen && _dragSlider == 0) SlideClose();
                                }));
                            }
                        }
                    }
                    catch { }
                }
            }
            return Win32.CallNextHookEx(_mouseHook, nCode, wParam, lParam);
        }

        public void SlideOpen()
        {
            if (_isOpen && !_isAnimating) return;

            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            _openX = wa.Right - _cardW - _pad - S(14);
            _closedX = Screen.PrimaryScreen.Bounds.Right + S(12);
            _topY = wa.Top + S(12) - _pad;

            _sys.Sample();
            CoreAudioVolume.GetVolume(out _volPct, out _volMuted);
            RefreshLiveDataAsync();

            RenderDashboard(_closedX);
            Win32.SetWindowPos(Handle, Win32.HWND_TOPMOST, _closedX, _topY, Width, Height, Win32.SWP_SHOWWINDOW);
            Win32.SetForegroundWindow(Handle);
            Focus();

            _isOpen = true;
            _animOpening = true;
            _animClock = Stopwatch.StartNew();
            _isAnimating = true;
            InstallOutsideClickHook();
            _animTimer.Start();
            _liveTimer.Start();
        }

        public void SlideClose()
        {
            if (!_isOpen) return;
            _isOpen = false;
            _animOpening = false;
            _dragSlider = 0;
            _hoverId = 0;
            RemoveOutsideClickHook();
            _liveTimer.Stop();

            _animClock = Stopwatch.StartNew();
            _isAnimating = true;
            _animTimer.Start();
        }

        private void OnAnimTick(object sender, EventArgs e)
        {
            double dur = _animOpening ? 165.0 : 125.0;
            double t = Math.Min(1.0, _animClock.Elapsed.TotalMilliseconds / dur);
            int curX;
            if (_animOpening)
            {
                double inv = 1.0 - t;
                double eased = 1.0 - (inv * inv * inv * inv);
                curX = (int)Math.Round(_closedX + (_openX - _closedX) * eased);
            }
            else
            {
                double eased = t * t * t;
                curX = (int)Math.Round(_openX + (_closedX - _openX) * eased);
            }

            Win32.SetWindowPos(Handle, IntPtr.Zero, curX, _topY, 0, 0, Win32.SWP_NOSIZE | Win32.SWP_NOZORDER | Win32.SWP_NOACTIVATE);

            if (t >= 1.0)
            {
                _animTimer.Stop();
                _isAnimating = false;
                if (!_animOpening)
                {
                    Win32.ShowWindow(Handle, 0 /* SW_HIDE */);
                    if (_backBuffer != null) { _backBuffer.Dispose(); _backBuffer = null; }
                }
            }
        }

        private void RefreshLiveDataAsync()
        {
            if (_pollBusy) return;
            _pollBusy = true;
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    _sys.Sample();
                    int v; bool m;
                    CoreAudioVolume.GetVolume(out v, out m);
                    int br = _brightPct;
                    if ((DateTime.UtcNow - _lastBrightWrite).TotalMilliseconds > 800)
                        br = LaptopBrightness.GetBrightness();
                    DashMediaSnap ms = _smtc.Poll();

                    if (IsHandleCreated && !IsDisposed)
                    {
                        BeginInvoke(new Action(delegate
                        {
                            if (_dragSlider != 1) { _volPct = v; _volMuted = m; }
                            if (_dragSlider != 2) { _brightPct = br; }
                            bool changed = (ms.TrackKey != _media.TrackKey);
                            _media = ms;
                            if (changed || (_coverBmp == null && ms.ThumbBytes != null))
                                UpdateCover(ms.ThumbBytes);
                            _eqPhase += 0.85f;
                            if (_isOpen && !_isAnimating) RenderDashboard(_openX);
                        }));
                    }
                }
                catch { }
                finally { _pollBusy = false; }
            });
        }

        private void FetchWeatherAsync()
        {
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072; // TLS 1.2
                    using (WebClient wc = new WebClient())
                    {
                        wc.Encoding = Encoding.UTF8;
                        wc.Headers.Add("User-Agent", "AetherDashboard/1.0");
                        string raw = wc.DownloadString("https://wttr.in/?format=%t|%C&lang=uk");
                        if (!string.IsNullOrEmpty(raw))
                        {
                            string[] parts = raw.Trim().Split('|');
                            string temp = parts[0].Replace("+", "").Trim();
                            string cond = (parts.Length > 1) ? parts[1].Trim() : "";
                            if (cond.Length > 16) cond = cond.Substring(0, 16) + "…";
                            _weatherText = temp + (string.IsNullOrEmpty(cond) ? "" : (" • " + cond));
                            if (IsHandleCreated && _isOpen && !_isAnimating)
                                BeginInvoke(new Action(delegate { RenderDashboard(_openX); }));
                        }
                    }
                }
                catch
                {
                    if (_weatherText == "Завантаження...") _weatherText = "Погода офлайн";
                }
            });
        }

        private void UpdateCover(byte[] bytes)
        {
            if (_coverBmp != null) { _coverBmp.Dispose(); _coverBmp = null; }
            _coverAccent = Color.FromArgb(145, 200, 255);
            if (bytes == null || bytes.Length == 0) return;
            try
            {
                using (MemoryStream ms = new MemoryStream(bytes))
                using (Bitmap raw = new Bitmap(ms))
                {
                    int sz = S(58);
                    Bitmap res = new Bitmap(sz, sz, PixelFormat.Format32bppArgb);
                    using (Graphics g = Graphics.FromImage(res))
                    {
                        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        int m = Math.Min(raw.Width, raw.Height);
                        g.DrawImage(raw, new Rectangle(0, 0, sz, sz), new Rectangle((raw.Width - m) / 2, (raw.Height - m) / 2, m, m), GraphicsUnit.Pixel);
                    }
                    _coverBmp = res;
                    _coverAccent = SampleAccent(res);
                }
            }
            catch { }
        }

        private static Color SampleAccent(Bitmap bmp)
        {
            long r = 0, g = 0, b = 0, c = 0;
            int step = Math.Max(1, bmp.Width / 10);
            for (int y = 0; y < bmp.Height; y += step)
                for (int x = 0; x < bmp.Width; x += step)
                {
                    Color px = bmp.GetPixel(x, y);
                    int mx = Math.Max(px.R, Math.Max(px.G, px.B));
                    if (mx < 45) continue;
                    r += px.R; g += px.G; b += px.B; c++;
                }
            if (c == 0) return Color.FromArgb(145, 200, 255);
            return Color.FromArgb((int)Math.Min(255, Math.Max(90, r / c)), (int)Math.Min(255, Math.Max(90, g / c)), (int)Math.Min(255, Math.Max(100, b / c)));
        }

        // --- Liquid Glass Rendering ---
        private void RenderDashboard(int winX)
        {
            if (!IsHandleCreated) return;
            if (_backBuffer == null || _backBuffer.Width != Width || _backBuffer.Height != Height)
            {
                if (_backBuffer != null) _backBuffer.Dispose();
                _backBuffer = new Bitmap(Width, Height, PixelFormat.Format32bppPArgb);
            }

            using (Graphics g = Graphics.FromImage(_backBuffer))
            {
                g.CompositingMode = CompositingMode.SourceCopy;
                g.Clear(Color.Transparent);
                g.CompositingMode = CompositingMode.SourceOver;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;

                Rectangle card = new Rectangle(_pad, _pad, _cardW, _cardH);
                int rad = S(24);

                // Ambient shadow
                for (int i = 4; i >= 1; i--)
                {
                    int sp = S(i * 2.8f);
                    Rectangle sr = new Rectangle(card.X - sp / 2, card.Y + S(i * 1.4f), card.Width + sp, card.Height + sp / 2);
                    using (GraphicsPath p = RoundRect(sr, rad + sp / 2))
                    using (SolidBrush sb = new SolidBrush(Color.FromArgb(20, 3, 6, 14)))
                        g.FillPath(sb, p);
                }

                DashTheme th = CurrentTheme;

                // Outer Shell (Theme-aware Liquid Glass / Smoked Glass)
                using (GraphicsPath cardPath = RoundRect(card, rad))
                {
                    g.SetClip(cardPath);

                    using (LinearGradientBrush scrim = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.Right, card.Bottom),
                        th.BgTop, th.BgBot))
                        g.FillRectangle(scrim, card);

                    // Subtle album-art chromatic glow near middle
                    using (GraphicsPath gp = new GraphicsPath())
                    {
                        gp.AddEllipse(card.X - S(40), card.Y + S(90), S(280), S(220));
                        using (PathGradientBrush pgb = new PathGradientBrush(gp))
                        {
                            pgb.CenterColor = Color.FromArgb(th.IsLiquidGlass ? 46 : 36, _coverAccent.R, _coverAccent.G, _coverAccent.B);
                            pgb.SurroundColors = new Color[] { Color.FromArgb(0, _coverAccent.R, _coverAccent.G, _coverAccent.B) };
                            g.FillPath(pgb, gp);
                        }
                    }

                    // Liquid Glass dome specular gradient
                    int topSheenA = th.IsLiquidGlass ? 64 : 26;
                    int botSheenA = th.IsLiquidGlass ? 26 : 10;
                    using (LinearGradientBrush lGrad = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.X, card.Bottom),
                        Color.FromArgb(topSheenA, 255, 255, 255), Color.FromArgb(botSheenA, 210, 235, 255)))
                    {
                        ColorBlend cb = new ColorBlend();
                        cb.Positions = new float[] { 0.0f, 0.22f, 0.78f, 1.0f };
                        cb.Colors = new Color[]
                        {
                            Color.FromArgb(topSheenA, 255, 255, 255),
                            Color.FromArgb(topSheenA / 4, 240, 248, 255),
                            Color.FromArgb(botSheenA / 3, 220, 238, 255),
                            Color.FromArgb(botSheenA, 215, 236, 255)
                        };
                        lGrad.InterpolationColors = cb;
                        g.FillRectangle(lGrad, card);
                    }

                    if (th.IsLiquidGlass)
                    {
                        Rectangle gloss = new Rectangle(card.X + S(14), card.Y + S(2), card.Width - S(28), S(24));
                        using (GraphicsPath gp = RoundRect(gloss, S(12)))
                        using (LinearGradientBrush gb = new LinearGradientBrush(
                            new Point(gloss.X, gloss.Y), new Point(gloss.X, gloss.Bottom),
                            Color.FromArgb(58, 255, 255, 255), Color.FromArgb(0, 255, 255, 255)))
                            g.FillPath(gb, gp);
                    }

                    // --- MODULES ---
                    int mx = card.X + S(16);
                    int mw = card.Width - S(32);
                    int y = card.Y + S(16);

                    // 1. Header: Clock + Weather Pill
                    DrawHeaderAndWeather(g, mx, y, mw);
                    y += S(54);

                    // 2. Mini Week Calendar Strip
                    DrawWeekCalendar(g, new Rectangle(mx, y, mw, S(54)));
                    y += S(64);

                    // 3. Media Player Inner Glass Card
                    DrawMediaCard(g, new Rectangle(mx, y, mw, S(96)));
                    y += S(106);

                    // 4. System Gauges Row (CPU, RAM, Battery)
                    DrawSystemGauges(g, new Rectangle(mx, y, mw, S(86)));
                    y += S(96);

                    // 5. Volume & Brightness Sliders Card
                    DrawSlidersCard(g, new Rectangle(mx, y, mw, S(88)));
                    y += S(98);

                    // 6. Quick Actions Row (4 squircles)
                    DrawQuickActions(g, new Rectangle(mx, y, mw, S(68)));
                    y += S(76);

                    // 7. Theme Switcher Footer Strip (5 live theme orbs)
                    DrawThemeBar(g, new Rectangle(mx, y, mw, S(26)));

                    g.ResetClip();

                    // Theme-aware double refraction rim
                    using (LinearGradientBrush rim = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.Right, card.Bottom),
                        th.RimTop, th.RimBot))
                    {
                        ColorBlend rb = new ColorBlend();
                        rb.Positions = new float[] { 0.0f, 0.35f, 0.65f, 1.0f };
                        rb.Colors = new Color[] { th.RimTop, th.RimMid, th.RimMid, th.RimBot };
                        rim.InterpolationColors = rb;
                        using (Pen p = new Pen(rim, S(1.35f)))
                            g.DrawPath(p, cardPath);
                    }
                }
            }

            Win32.SetLayeredBitmap(Handle, _backBuffer, winX, _topY);
        }

        private void DrawSubGlass(Graphics g, Rectangle r, int rad)
        {
            DashTheme th = CurrentTheme;
            using (GraphicsPath p = RoundRect(r, rad))
            {
                using (LinearGradientBrush b = new LinearGradientBrush(
                    new Point(r.X, r.Y), new Point(r.X, r.Bottom),
                    th.SubTop, th.SubBot))
                    g.FillPath(b, p);
                using (LinearGradientBrush rim = new LinearGradientBrush(
                    new Point(r.X, r.Y), new Point(r.Right, r.Bottom),
                    th.SubRim, Color.FromArgb(28, th.SubRim.R, th.SubRim.G, th.SubRim.B)))
                using (Pen pen = new Pen(rim, 1.0f))
                    g.DrawPath(pen, p);
            }
        }

        private void DrawThemeBar(Graphics g, Rectangle r)
        {
            DashTheme th = CurrentTheme;
            using (Font f = new Font("Segoe UI Semibold", 7.8f, FontStyle.Regular))
            using (SolidBrush tb = new SolidBrush(th.TextSub))
            using (StringFormat sfL = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center })
            {
                g.DrawString("Тема: " + th.Name, f, tb, new RectangleF(r.X + S(4), r.Y, S(175), r.Height), sfL);
            }

            int dotD = S(15);
            int gap = S(9);
            int totalW = _themes.Length * dotD + (_themes.Length - 1) * gap;
            int sx = r.Right - S(4) - totalW;
            int sy = r.Y + (r.Height - dotD) / 2;

            for (int i = 0; i < _themes.Length; i++)
            {
                Rectangle dr = new Rectangle(sx + i * (dotD + gap), sy, dotD, dotD);
                _rThemes[i] = new Rectangle(dr.X - S(3), dr.Y - S(3), dr.Width + S(6), dr.Height + S(6));
                bool active = (_cfg.ThemeIndex == i);
                bool hov = (_hoverId == 20 + i);

                using (SolidBrush cb = new SolidBrush(_themes[i].SwatchColor))
                    g.FillEllipse(cb, dr);

                if (active)
                {
                    using (Pen ap = new Pen(Color.White, S(1.8f)))
                        g.DrawEllipse(ap, dr.X - S(2.2f), dr.Y - S(2.2f), dr.Width + S(4.4f), dr.Height + S(4.4f));
                }
                else if (hov)
                {
                    using (Pen hp = new Pen(Color.FromArgb(165, 255, 255, 255), S(1.2f)))
                        g.DrawEllipse(hp, dr.X - S(1.2f), dr.Y - S(1.2f), dr.Width + S(2.4f), dr.Height + S(2.4f));
                }
                else
                {
                    using (Pen bp = new Pen(Color.FromArgb(80, 255, 255, 255), 1.0f))
                        g.DrawEllipse(bp, dr);
                }
            }
        }

        private void DrawHeaderAndWeather(Graphics g, int x, int y, int w)
        {
            DateTime now = DateTime.Now;
            string[] daysUk = { "Неділя", "Понеділок", "Вівторок", "Середа", "Четвер", "П'ятниця", "Субота" };
            string[] monthsUk = { "", "січ.", "лют.", "бер.", "квіт.", "трав.", "черв.", "лип.", "серп.", "вер.", "жовт.", "лист.", "груд." };

            using (Font fTime = new Font("Segoe UI Light", 21f, FontStyle.Regular))
            using (Font fDate = new Font("Segoe UI", 8.5f, FontStyle.Regular))
            using (Font fWeath = new Font("Segoe UI Semibold", 8.2f, FontStyle.Regular))
            using (SolidBrush wB = new SolidBrush(Color.White))
            using (SolidBrush subB = new SolidBrush(Color.FromArgb(205, 224, 238, 255)))
            using (StringFormat sfL = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center })
            using (StringFormat sfC = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center, Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap })
            {
                g.DrawString(now.ToString("HH:mm"), fTime, wB, new RectangleF(x, y - S(4), S(130), S(34)), sfL);
                string dateStr = daysUk[(int)now.DayOfWeek] + ", " + now.Day + " " + monthsUk[now.Month];
                g.DrawString(dateStr, fDate, subB, new RectangleF(x + S(2), y + S(30), S(160), S(18)), sfL);

                // Weather liquid glass pill on right
                Rectangle wp = new Rectangle(x + w - S(156), y + S(6), S(156), S(30));
                DrawSubGlass(g, wp, S(15));
                g.DrawString("☁ " + _weatherText, fWeath, wB, new RectangleF(wp.X + S(8), wp.Y, wp.Width - S(16), wp.Height), sfC);
            }
        }

        private void DrawWeekCalendar(Graphics g, Rectangle r)
        {
            DrawSubGlass(g, r, S(14));
            DateTime today = DateTime.Today;
            int dow = ((int)today.DayOfWeek + 6) % 7; // Mon=0..Sun=6
            DateTime monday = today.AddDays(-dow);
            string[] shortUk = { "Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Нд" };

            int colW = (r.Width - S(12)) / 7;
            using (Font fDow = new Font("Segoe UI", 7.4f, FontStyle.Regular))
            using (Font fDay = new Font("Segoe UI Semibold", 9.0f, FontStyle.Regular))
            using (StringFormat sfC = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
            {
                for (int i = 0; i < 7; i++)
                {
                    DateTime d = monday.AddDays(i);
                    bool isToday = (d.Date == today);
                    int cx = r.X + S(6) + i * colW;
                    Rectangle cell = new Rectangle(cx + S(2), r.Y + S(5), colW - S(4), r.Height - S(10));

                    if (isToday)
                    {
                        using (GraphicsPath tp = RoundRect(cell, S(10)))
                        using (LinearGradientBrush tb = new LinearGradientBrush(
                            new Point(cell.X, cell.Y), new Point(cell.X, cell.Bottom),
                            Color.FromArgb(115, 255, 255, 255), Color.FromArgb(48, 200, 230, 255)))
                        using (Pen tpen = new Pen(Color.FromArgb(190, 255, 255, 255), 1.0f))
                        {
                            g.FillPath(tb, tp);
                            g.DrawPath(tpen, tp);
                        }
                    }

                    using (SolidBrush db = new SolidBrush(isToday ? Color.White : Color.FromArgb(165, 210, 228, 250)))
                        g.DrawString(shortUk[i], fDow, db, new RectangleF(cell.X, cell.Y + S(3), cell.Width, S(15)), sfC);
                    using (SolidBrush nb = new SolidBrush(isToday ? Color.White : Color.FromArgb(230, 238, 250, 255)))
                        g.DrawString(d.Day.ToString(), fDay, nb, new RectangleF(cell.X, cell.Y + S(18), cell.Width, S(22)), sfC);
                }
            }
        }

        private void DrawMediaCard(Graphics g, Rectangle r)
        {
            DrawSubGlass(g, r, S(16));

            int artSz = S(58);
            Rectangle artR = new Rectangle(r.X + S(12), r.Y + S(14), artSz, artSz);
            using (GraphicsPath ap = RoundRect(artR, S(11)))
            {
                Region prev = g.Clip;
                g.SetClip(ap, CombineMode.Intersect);
                if (_coverBmp != null) g.DrawImage(_coverBmp, artR);
                else
                {
                    using (LinearGradientBrush fb = new LinearGradientBrush(new Point(artR.X, artR.Y), new Point(artR.Right, artR.Bottom),
                        Color.FromArgb(80, 255, 255, 255), Color.FromArgb(24, 195, 225, 255)))
                        g.FillRectangle(fb, artR);
                    using (Font fn = new Font("Segoe UI Symbol", 18f, FontStyle.Regular))
                    using (SolidBrush nb = new SolidBrush(Color.White))
                    using (StringFormat sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
                        g.DrawString("♫", fn, nb, artR, sf);
                }
                g.Clip = prev;
                using (Pen bp = new Pen(Color.FromArgb(130, 255, 255, 255), 1.0f))
                    g.DrawPath(bp, ap);
            }

            int ix = artR.Right + S(12);
            int iw = r.Right - ix - S(12);
            using (Font fT = new Font("Segoe UI Semibold", 9.6f, FontStyle.Regular))
            using (Font fA = new Font("Segoe UI", 8.2f, FontStyle.Regular))
            using (StringFormat sfL = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center, Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap })
            {
                using (SolidBrush tb = new SolidBrush(Color.White))
                    g.DrawString(_media.Title, fT, tb, new RectangleF(ix, r.Y + S(12), iw, S(20)), sfL);
                using (SolidBrush ab = new SolidBrush(Color.FromArgb(195, 220, 236, 255)))
                    g.DrawString(_media.Artist, fA, ab, new RectangleF(ix, r.Y + S(31), iw, S(16)), sfL);
            }

            // Media buttons
            int cy = r.Y + S(50);
            int bSz = S(24);
            int pSz = S(28);
            _rPrev = new Rectangle(ix, cy + S(2), bSz, bSz);
            _rPlay = new Rectangle(_rPrev.Right + S(8), cy, pSz, pSz);
            _rNext = new Rectangle(_rPlay.Right + S(8), cy + S(2), bSz, bSz);

            DrawMediaSkip(g, _rPrev, false, _hoverId == 1);
            DrawMediaPlayOrb(g, _rPlay, _media.IsPlaying, _hoverId == 2);
            DrawMediaSkip(g, _rNext, true, _hoverId == 3);

            // Progress bar
            Rectangle bar = new Rectangle(r.X + S(12), r.Bottom - S(10), r.Width - S(24), S(3.5f));
            using (GraphicsPath tp = RoundRect(bar, S(2)))
            using (SolidBrush tb = new SolidBrush(Color.FromArgb(45, 255, 255, 255)))
                g.FillPath(tb, tp);
            if (_media.DurationSec > 1)
            {
                double pos = _media.PositionSec + (_media.IsPlaying ? (DateTime.UtcNow - _media.SnapshotUtc).TotalSeconds : 0);
                double frac = Math.Max(0.0, Math.Min(1.0, pos / _media.DurationSec));
                if (frac > 0.01)
                {
                    int fw = Math.Max(bar.Height, (int)Math.Round(bar.Width * frac));
                    using (GraphicsPath fp = RoundRect(new Rectangle(bar.X, bar.Y, fw, bar.Height), S(2)))
                    using (SolidBrush fb = new SolidBrush(Color.FromArgb(240, 255, 255, 255)))
                        g.FillPath(fb, fp);
                }
            }
        }

        private void DrawMediaPlayOrb(Graphics g, Rectangle r, bool playing, bool hov)
        {
            using (LinearGradientBrush bg = new LinearGradientBrush(new Point(r.X, r.Y), new Point(r.X, r.Bottom),
                Color.FromArgb(hov ? 135 : 95, 255, 255, 255), Color.FromArgb(hov ? 65 : 38, 200, 230, 255)))
                g.FillEllipse(bg, r);
            using (Pen rim = new Pen(Color.FromArgb(215, 255, 255, 255), 1.1f))
                g.DrawEllipse(rim, r);

            using (SolidBrush b = new SolidBrush(Color.White))
            {
                int cx = r.X + r.Width / 2;
                int cy = r.Y + r.Height / 2;
                if (playing)
                {
                    int bw = S(2.8f), bh = S(9.5f);
                    g.FillRectangle(b, cx - bw - S(1.4f), cy - bh / 2, bw, bh);
                    g.FillRectangle(b, cx + S(1.4f), cy - bh / 2, bw, bh);
                }
                else
                {
                    PointF[] tri = { new PointF(cx - S(2.8f), cy - S(4.8f)), new PointF(cx + S(5.0f), cy), new PointF(cx - S(2.8f), cy + S(4.8f)) };
                    g.FillPolygon(b, tri);
                }
            }
        }

        private void DrawMediaSkip(Graphics g, Rectangle r, bool next, bool hov)
        {
            if (hov)
            {
                using (SolidBrush hb = new SolidBrush(Color.FromArgb(48, 255, 255, 255)))
                    g.FillEllipse(hb, r);
            }
            int cx = r.X + r.Width / 2;
            int cy = r.Y + r.Height / 2;
            using (SolidBrush b = new SolidBrush(hov ? Color.White : Color.FromArgb(220, 235, 248, 255)))
            {
                if (next)
                {
                    PointF[] tri = { new PointF(cx - S(4.2f), cy - S(4f)), new PointF(cx + S(2.2f), cy), new PointF(cx - S(4.2f), cy + S(4f)) };
                    g.FillPolygon(b, tri);
                    g.FillRectangle(b, cx + S(2.8f), cy - S(4f), S(1.8f), S(8f));
                }
                else
                {
                    PointF[] tri = { new PointF(cx + S(4.2f), cy - S(4f)), new PointF(cx - S(2.2f), cy), new PointF(cx + S(4.2f), cy + S(4f)) };
                    g.FillPolygon(b, tri);
                    g.FillRectangle(b, cx - S(4.6f), cy - S(4f), S(1.8f), S(8f));
                }
            }
        }

        private void DrawSystemGauges(Graphics g, Rectangle r)
        {
            DashTheme th = CurrentTheme;
            int gap = S(10);
            int cardW = (r.Width - gap * 2) / 3;
            DrawSingleGauge(g, new Rectangle(r.X, r.Y, cardW, r.Height), "CPU", _sys.CpuPct, th.CpuCol);
            DrawSingleGauge(g, new Rectangle(r.X + cardW + gap, r.Y, cardW, r.Height), "RAM", _sys.RamPct, th.RamCol);
            DrawSingleGauge(g, new Rectangle(r.X + (cardW + gap) * 2, r.Y, r.Width - (cardW + gap) * 2, r.Height),
                _sys.BatCharging ? "⚡ БАТ" : "БАТАРЕЯ", _sys.BatPct, th.BatCol);
        }

        private void DrawSingleGauge(Graphics g, Rectangle r, string label, int pct, Color arcCol)
        {
            DrawSubGlass(g, r, S(14));
            int ringSz = S(46);
            Rectangle ringR = new Rectangle(r.X + (r.Width - ringSz) / 2, r.Y + S(10), ringSz, ringSz);

            using (Pen bgPen = new Pen(Color.FromArgb(40, 255, 255, 255), S(4.2f)))
                g.DrawArc(bgPen, ringR, 0, 360);

            float sweep = Math.Max(4f, (pct / 100f) * 360f);
            using (Pen fgPen = new Pen(arcCol, S(4.2f)))
            {
                fgPen.StartCap = LineCap.Round;
                fgPen.EndCap = LineCap.Round;
                g.DrawArc(fgPen, ringR, -90, sweep);
            }

            using (Font fVal = new Font("Segoe UI Semibold", 8.5f, FontStyle.Regular))
            using (Font fLbl = new Font("Segoe UI", 7.4f, FontStyle.Regular))
            using (StringFormat sfC = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
            {
                using (SolidBrush vb = new SolidBrush(Color.White))
                    g.DrawString(pct + "%", fVal, vb, ringR, sfC);
                using (SolidBrush lb = new SolidBrush(Color.FromArgb(195, 220, 236, 255)))
                    g.DrawString(label, fLbl, lb, new RectangleF(r.X, ringR.Bottom + S(6), r.Width, S(16)), sfC);
            }
        }

        private void DrawSlidersCard(Graphics g, Rectangle r)
        {
            DrawSubGlass(g, r, S(16));
            int padX = S(14);
            int rowH = r.Height / 2;

            // Volume row
            Rectangle vr = new Rectangle(r.X + padX, r.Y + S(6), r.Width - padX * 2, rowH - S(8));
            _rVolIcon = new Rectangle(vr.X, vr.Y, S(26), vr.Height);
            _rVolTrack = new Rectangle(vr.X + S(32), vr.Y + (vr.Height - S(8)) / 2, vr.Width - S(74), S(8));
            DrawSliderRow(g, vr, _volMuted ? "🔇" : "🔊", _volPct, _rVolTrack, _hoverId == 4);

            // Brightness row
            Rectangle br = new Rectangle(r.X + padX, r.Y + rowH + S(2), r.Width - padX * 2, rowH - S(8));
            _rBrightTrack = new Rectangle(br.X + S(32), br.Y + (br.Height - S(8)) / 2, br.Width - S(74), S(8));
            DrawSliderRow(g, br, "☀", _brightPct, _rBrightTrack, false);
        }

        private void DrawSliderRow(Graphics g, Rectangle rowR, string glyph, int pct, Rectangle track, bool iconHov)
        {
            using (Font fG = new Font("Segoe UI Symbol", 10.5f, FontStyle.Regular))
            using (Font fP = new Font("Segoe UI Semibold", 8.2f, FontStyle.Regular))
            using (StringFormat sfC = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
            using (StringFormat sfR = new StringFormat { Alignment = StringAlignment.Far, LineAlignment = StringAlignment.Center })
            {
                if (iconHov)
                {
                    using (SolidBrush hb = new SolidBrush(Color.FromArgb(42, 255, 255, 255)))
                        g.FillEllipse(hb, rowR.X, rowR.Y + S(2), S(24), S(24));
                }
                using (SolidBrush gb = new SolidBrush(Color.White))
                    g.DrawString(glyph, fG, gb, new RectangleF(rowR.X, rowR.Y, S(24), rowR.Height), sfC);

                using (GraphicsPath tp = RoundRect(track, track.Height / 2))
                using (SolidBrush tb = new SolidBrush(Color.FromArgb(46, 255, 255, 255)))
                    g.FillPath(tb, tp);

                DashTheme curTh = CurrentTheme;
                int fw = Math.Max(track.Height, (int)Math.Round(track.Width * (pct / 100.0)));
                Rectangle fr = new Rectangle(track.X, track.Y, fw, track.Height);
                using (GraphicsPath fp = RoundRect(fr, track.Height / 2))
                using (LinearGradientBrush fb = new LinearGradientBrush(
                    new Point(track.X, track.Y), new Point(track.Right, track.Y),
                    curTh.Accent1, curTh.Accent2))
                    g.FillPath(fb, fp);

                int td = S(14);
                int tx = track.X + (int)Math.Round((track.Width - td) * (pct / 100.0));
                Rectangle tr = new Rectangle(tx, track.Y + (track.Height - td) / 2, td, td);
                using (SolidBrush th = new SolidBrush(Color.White))
                using (Pen tpPen = new Pen(Color.FromArgb(140, 180, 220, 255), 1.2f))
                {
                    g.FillEllipse(th, tr);
                    g.DrawEllipse(tpPen, tr);
                }

                using (SolidBrush pb = new SolidBrush(Color.FromArgb(225, 235, 248, 255)))
                    g.DrawString(pct + "%", fP, pb, new RectangleF(track.Right + S(4), rowR.Y, S(36), rowR.Height), sfR);
            }
        }

        private void DrawQuickActions(Graphics g, Rectangle r)
        {
            string[] glyphs = { "✂", "⊞", "🔒", "☾" };
            string[] labels = { "Скрин", "Стіл 2.0", "Блок", "Сон" };
            int gap = S(9);
            int tw = (r.Width - gap * 3) / 4;

            using (Font fG = new Font("Segoe UI Symbol", 13.5f, FontStyle.Regular))
            using (Font fL = new Font("Segoe UI", 7.8f, FontStyle.Regular))
            using (StringFormat sfC = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
            {
                for (int i = 0; i < 4; i++)
                {
                    Rectangle tile = new Rectangle(r.X + i * (tw + gap), r.Y, tw, r.Height);
                    _rActions[i] = tile;
                    bool hov = (_hoverId == 10 + i);

                    using (GraphicsPath tp = RoundRect(tile, S(14)))
                    {
                        using (LinearGradientBrush bg = new LinearGradientBrush(
                            new Point(tile.X, tile.Y), new Point(tile.X, tile.Bottom),
                            Color.FromArgb(hov ? 82 : 38, 255, 255, 255), Color.FromArgb(hov ? 38 : 16, 200, 228, 255)))
                            g.FillPath(bg, tp);
                        using (Pen rim = new Pen(Color.FromArgb(hov ? 190 : 88, 255, 255, 255), 1.1f))
                            g.DrawPath(rim, tp);
                    }

                    using (SolidBrush gb = new SolidBrush(Color.White))
                        g.DrawString(glyphs[i], fG, gb, new RectangleF(tile.X, tile.Y + S(8), tile.Width, S(28)), sfC);
                    using (SolidBrush lb = new SolidBrush(Color.FromArgb(220, 232, 246, 255)))
                        g.DrawString(labels[i], fL, lb, new RectangleF(tile.X, tile.Y + S(40), tile.Width, S(18)), sfC);
                }
            }
        }

        private int HitTest(Point pt)
        {
            if (_rPrev.Contains(pt)) return 1;
            if (_rPlay.Contains(pt)) return 2;
            if (_rNext.Contains(pt)) return 3;
            if (_rVolIcon.Contains(pt)) return 4;
            for (int i = 0; i < 4; i++) if (_rActions[i].Contains(pt)) return 10 + i;
            for (int i = 0; i < _themes.Length; i++) if (_rThemes[i].Contains(pt)) return 20 + i;
            return 0;
        }

        private Rectangle ExpandHit(Rectangle r)
        {
            return new Rectangle(r.X - S(6), r.Y - S(10), r.Width + S(12), r.Height + S(20));
        }

        private void ApplySliderAt(int sliderId, int mx)
        {
            Rectangle tr = (sliderId == 1) ? _rVolTrack : _rBrightTrack;
            if (tr.Width <= 0) return;
            double ratio = Math.Max(0.0, Math.Min(1.0, (double)(mx - tr.X) / tr.Width));
            int pct = (int)Math.Round(ratio * 100.0);
            if (sliderId == 1)
            {
                _volPct = pct;
                _volMuted = (pct == 0);
                RenderDashboard(_openX);
                int v = pct;
                ThreadPool.QueueUserWorkItem(delegate { CoreAudioVolume.SetVolume(v); });
            }
            else if (sliderId == 2)
            {
                _brightPct = pct;
                _lastBrightWrite = DateTime.UtcNow;
                RenderDashboard(_openX);
                int b = pct;
                ThreadPool.QueueUserWorkItem(delegate { LaptopBrightness.SetBrightness(b); });
            }
        }

        private void OnDashMouseMove(object sender, MouseEventArgs e)
        {
            if (!_isOpen || _isAnimating) return;
            if (_dragSlider != 0)
            {
                ApplySliderAt(_dragSlider, e.X);
                return;
            }
            int h = HitTest(e.Location);
            bool onSlider = ExpandHit(_rVolTrack).Contains(e.Location) || ExpandHit(_rBrightTrack).Contains(e.Location);
            Cursor = (h != 0 || onSlider) ? Cursors.Hand : Cursors.Default;
            if (h != _hoverId)
            {
                _hoverId = h;
                RenderDashboard(_openX);
            }
        }

        private void OnDashMouseDown(object sender, MouseEventArgs e)
        {
            if (!_isOpen || _isAnimating || e.Button != MouseButtons.Left) return;

            if (ExpandHit(_rVolTrack).Contains(e.Location))
            {
                _dragSlider = 1; Capture = true; ApplySliderAt(1, e.X); return;
            }
            if (ExpandHit(_rBrightTrack).Contains(e.Location))
            {
                _dragSlider = 2; Capture = true; ApplySliderAt(2, e.X); return;
            }

            int h = HitTest(e.Location);
            if (h == 1) { ThreadPool.QueueUserWorkItem(delegate { _smtc.Prev(); Thread.Sleep(180); RefreshLiveDataAsync(); }); }
            else if (h == 2) { _media.IsPlaying = !_media.IsPlaying; RenderDashboard(_openX); ThreadPool.QueueUserWorkItem(delegate { _smtc.TogglePlay(); Thread.Sleep(180); RefreshLiveDataAsync(); }); }
            else if (h == 3) { ThreadPool.QueueUserWorkItem(delegate { _smtc.Next(); Thread.Sleep(180); RefreshLiveDataAsync(); }); }
            else if (h == 4) { _volMuted = !_volMuted; RenderDashboard(_openX); ThreadPool.QueueUserWorkItem(delegate { CoreAudioVolume.ToggleMute(); }); }
            else if (h == 10) // Screenshot
            {
                SlideClose();
                ThreadPool.QueueUserWorkItem(delegate { Thread.Sleep(180); try { Process.Start("ms-screenclip:"); } catch { } });
            }
            else if (h == 11) // Desktop 2.0 toggle
            {
                SlideClose();
                uint d2Msg = Win32.RegisterWindowMessage("WM_AETHER_DESKTOP2_TOGGLE");
                if (d2Msg != 0) Win32.PostMessage(new IntPtr(0xffff), d2Msg, IntPtr.Zero, IntPtr.Zero);
            }
            else if (h == 12) // Lock
            {
                SlideClose();
                Win32.LockWorkStation();
            }
            else if (h == 13) // Sleep
            {
                SlideClose();
                Application.SetSuspendState(PowerState.Suspend, false, false);
            }
            else if (h >= 20 && h < 20 + _themes.Length)
            {
                SelectTheme(h - 20);
            }
        }

        private void OnDashMouseUp(object sender, MouseEventArgs e)
        {
            if (_dragSlider != 0) { _dragSlider = 0; Capture = false; }
        }

        private static GraphicsPath RoundRect(Rectangle r, int radius)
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

            uint toggleMsg = Win32.RegisterWindowMessage("WM_AETHER_DASHBOARD_TOGGLE");
            bool createdNew;
            using (Mutex mutex = new Mutex(true, @"Local\AetherDashboardMutex", out createdNew))
            {
                if (!createdNew)
                {
                    Win32.PostMessage(new IntPtr(0xffff), toggleMsg, IntPtr.Zero, IntPtr.Zero);
                    return;
                }
                Application.Run(new DashboardForm(toggleMsg));
            }
        }
    }
}
