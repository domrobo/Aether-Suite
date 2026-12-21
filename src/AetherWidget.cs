using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Win32;
using Windows.Foundation;
using Windows.Media.Control;
using Windows.Storage.Streams;
using Point = System.Drawing.Point;
using Size = System.Drawing.Size;

namespace AetherMediaWidget
{
    public class WidgetConfig
    {
        public int PosX { get; set; }
        public int PosY { get; set; }
        public bool HasCustomPos { get; set; }
        public int CardAlpha { get; set; }
        public bool AlwaysOnTop { get; set; }
        public bool CompactMode { get; set; }
        public bool IsHidden { get; set; }

        public WidgetConfig()
        {
            HasCustomPos = false;
            CardAlpha = 115;
            AlwaysOnTop = false;
            CompactMode = false;
            IsHidden = false;
        }
    }

    public class MediaSnapshot
    {
        public bool HasSession;
        public string Title;
        public string Artist;
        public string SourceApp;
        public bool IsPlaying;
        public double PositionSec;
        public double DurationSec;
        public DateTime SnapshotUtc;
        public byte[] ThumbBytes;
        public string TrackKey;
    }

    internal static class Win32
    {
        public const int GWL_EXSTYLE = -20;
        public const int WS_EX_LAYERED = 0x00080000;
        public const int WS_EX_TOOLWINDOW = 0x00000080;
        public const int WS_EX_TOPMOST = 0x00000008;
        public const int WS_EX_NOACTIVATE = 0x08000000;

        public const int WM_HOTKEY = 0x0312;
        public const uint MOD_ALT = 0x0001;
        public const uint VK_M = 0x4D;

        public static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);
        public static readonly IntPtr HWND_NOTOPMOST = new IntPtr(-2);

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

        public const uint WINEVENT_OUTOFCONTEXT = 0x0000;
        public const uint WINEVENT_SKIPOWNPROCESS = 0x0002;

        [StructLayout(LayoutKind.Sequential)]
        public struct POINT { public int X; public int Y; }

        [StructLayout(LayoutKind.Sequential)]
        public struct SIZE { public int cx; public int cy; }

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT { public int Left, Top, Right, Bottom; }

        [StructLayout(LayoutKind.Sequential, Pack = 1)]
        public struct BLENDFUNCTION
        {
            public byte BlendOp;
            public byte BlendFlags;
            public byte SourceConstantAlpha;
            public byte AlphaFormat;
        }

        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
        public delegate void WinEventDelegate(IntPtr hWinEventHook, uint eventType, IntPtr hwnd, int idObject, int idChild, uint dwEventThread, uint dwmsEventTime);

        [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr hWnd, int nIndex);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);
        [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr hWnd, int id);
        [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll", CharSet = CharSet.Auto)] public static extern uint RegisterWindowMessage(string lpString);
        [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
        [DllImport("user32.dll")] public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
        [DllImport("user32.dll")] public static extern IntPtr FindWindowEx(IntPtr hwndParent, IntPtr hwndChildAfter, string lpszClass, string lpszWindow);
        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hWnd);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, System.Text.StringBuilder lpClassName, int nMaxCount);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextLength(IntPtr hWnd);
        [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd, int dwAttribute, out int pvAttribute, int cbAttribute);
        [DllImport("user32.dll")] public static extern IntPtr SetWinEventHook(uint eventMin, uint eventMax, IntPtr hmodWinEventProc, WinEventDelegate lpfnWinEventProc, uint idProcess, uint idThread, uint dwFlags);
        [DllImport("user32.dll")] public static extern bool UnhookWinEvent(IntPtr hWinEventHook);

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

        // Returns true when no open normal app window covers the widget's card rectangle (works with Wallpaper Engine & Win+D!)
        public static bool IsWidgetAreaClear(IntPtr selfHwnd, Rectangle cardScreenRect)
        {
            IntPtr deskHost = GetDesktopHostWindow();
            bool covered = false;
            System.Text.StringBuilder sbCls = new System.Text.StringBuilder(128);

            EnumWindows(delegate(IntPtr hwnd, IntPtr l)
            {
                if (hwnd == deskHost) return false;
                if (hwnd == selfHwnd) return true;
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

                if (GetWindowTextLength(hwnd) == 0) return true;

                RECT r;
                if (!GetWindowRect(hwnd, out r)) return true;
                int w = r.Right - r.Left;
                int h = r.Bottom - r.Top;
                if (w < 160 || h < 120) return true;

                Rectangle winRect = new Rectangle(r.Left, r.Top, w, h);
                if (winRect.IntersectsWith(cardScreenRect))
                {
                    covered = true;
                    return false;
                }
                return true;
            }, IntPtr.Zero);

            return !covered;
        }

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

        public static void SendMediaKey(byte vk)
        {
            keybd_event(vk, 0, 0, UIntPtr.Zero);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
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

    // Native WinRT SMTC bridge (zero external dependencies, runs on background thread)
    public class SmtcBridge
    {
        private GlobalSystemMediaTransportControlsSessionManager _manager;
        private string _lastThumbTrackKey = "";
        private byte[] _cachedThumbBytes = null;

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

        private void EnsureManager()
        {
            if (_manager != null) return;
            try
            {
                _manager = WaitOp(GlobalSystemMediaTransportControlsSessionManager.RequestAsync(), 2000);
            }
            catch { _manager = null; }
        }

        private GlobalSystemMediaTransportControlsSession GetBestSession()
        {
            EnsureManager();
            if (_manager == null) return null;
            try
            {
                GlobalSystemMediaTransportControlsSession cur = _manager.GetCurrentSession();
                if (cur != null) return cur;
                var list = _manager.GetSessions();
                if (list != null && list.Count > 0) return list[0];
            }
            catch { }
            return null;
        }

        public MediaSnapshot Poll()
        {
            MediaSnapshot snap = new MediaSnapshot
            {
                HasSession = false,
                Title = "Немає активного треку",
                Artist = "Запусти Spotify або музику в браузері",
                SourceApp = "AETHER PLAYER",
                IsPlaying = false,
                PositionSec = 0,
                DurationSec = 0,
                SnapshotUtc = DateTime.UtcNow,
                ThumbBytes = null,
                TrackKey = ""
            };

            try
            {
                GlobalSystemMediaTransportControlsSession session = GetBestSession();
                if (session == null) return snap;

                snap.HasSession = true;
                snap.SourceApp = FormatSourceApp(session.SourceAppUserModelId);

                GlobalSystemMediaTransportControlsSessionPlaybackInfo pb = session.GetPlaybackInfo();
                if (pb != null)
                {
                    snap.IsPlaying = (pb.PlaybackStatus == GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing);
                }

                GlobalSystemMediaTransportControlsSessionTimelineProperties tl = session.GetTimelineProperties();
                if (tl != null)
                {
                    snap.DurationSec = Math.Max(0, (tl.EndTime - tl.StartTime).TotalSeconds);
                    snap.PositionSec = Math.Max(0, (tl.Position - tl.StartTime).TotalSeconds);
                    if (snap.DurationSec > 0 && snap.PositionSec > snap.DurationSec)
                        snap.PositionSec = snap.DurationSec;
                }

                GlobalSystemMediaTransportControlsSessionMediaProperties props = WaitOp(session.TryGetMediaPropertiesAsync(), 1200);
                if (props != null)
                {
                    string title = (props.Title ?? "").Trim();
                    string artist = (props.Artist ?? "").Trim();
                    if (string.IsNullOrEmpty(artist)) artist = (props.AlbumArtist ?? "").Trim();
                    if (string.IsNullOrEmpty(artist)) artist = snap.SourceApp;
                    if (string.IsNullOrEmpty(title)) title = "Без назви";

                    snap.Title = title;
                    snap.Artist = artist;
                    snap.TrackKey = title + "|" + artist + "|" + snap.SourceApp;

                    if (snap.TrackKey == _lastThumbTrackKey && _cachedThumbBytes != null)
                    {
                        snap.ThumbBytes = _cachedThumbBytes;
                    }
                    else
                    {
                        byte[] imgBytes = ReadThumbnailBytes(props.Thumbnail);
                        _lastThumbTrackKey = snap.TrackKey;
                        _cachedThumbBytes = imgBytes;
                        snap.ThumbBytes = imgBytes;
                    }
                }
            }
            catch { }

            return snap;
        }

        private static byte[] ReadThumbnailBytes(IRandomAccessStreamReference thumbRef)
        {
            if (thumbRef == null) return null;
            try
            {
                using (IRandomAccessStreamWithContentType stream = WaitOp(thumbRef.OpenReadAsync(), 1200))
                {
                    if (stream == null || stream.Size == 0 || stream.Size > 8 * 1024 * 1024) return null;
                    uint len = (uint)stream.Size;
                    using (DataReader reader = new DataReader(stream.GetInputStreamAt(0)))
                    {
                        uint loaded = WaitOp(reader.LoadAsync(len), 1200);
                        if (loaded == 0) return null;
                        byte[] buf = new byte[loaded];
                        reader.ReadBytes(buf);
                        return buf;
                    }
                }
            }
            catch { return null; }
        }

        private static string FormatSourceApp(string appId)
        {
            if (string.IsNullOrEmpty(appId)) return "MEDIA";
            string lower = appId.ToLowerInvariant();
            if (lower.Contains("spotify")) return "SPOTIFY";
            if (lower.Contains("chrome")) return "CHROME";
            if (lower.Contains("msedge") || lower.Contains("edge")) return "EDGE";
            if (lower.Contains("firefox")) return "FIREFOX";
            if (lower.Contains("opera")) return "OPERA";
            if (lower.Contains("brave")) return "BRAVE";
            if (lower.Contains("telegram") || lower.Contains("ayugram")) return "TELEGRAM";
            if (lower.Contains("vlc")) return "VLC";
            if (lower.Contains("music") || lower.Contains("zune")) return "MEDIA PLAYER";

            int bang = appId.LastIndexOf('!');
            if (bang >= 0 && bang + 1 < appId.Length) appId = appId.Substring(bang + 1);
            int dot = appId.LastIndexOf('.');
            if (dot > 0) appId = appId.Substring(0, dot);
            if (appId.Length > 14) appId = appId.Substring(0, 14);
            return appId.ToUpperInvariant();
        }

        public void TogglePlayPause()
        {
            try
            {
                GlobalSystemMediaTransportControlsSession s = GetBestSession();
                if (s != null) { WaitOp(s.TryTogglePlayPauseAsync(), 800); return; }
            }
            catch { }
            Win32.SendMediaKey(Win32.VK_MEDIA_PLAY_PAUSE);
        }

        public void NextTrack()
        {
            try
            {
                GlobalSystemMediaTransportControlsSession s = GetBestSession();
                if (s != null) { WaitOp(s.TrySkipNextAsync(), 800); return; }
            }
            catch { }
            Win32.SendMediaKey(Win32.VK_MEDIA_NEXT_TRACK);
        }

        public void PrevTrack()
        {
            try
            {
                GlobalSystemMediaTransportControlsSession s = GetBestSession();
                if (s != null) { WaitOp(s.TrySkipPreviousAsync(), 800); return; }
            }
            catch { }
            Win32.SendMediaKey(Win32.VK_MEDIA_PREV_TRACK);
        }
    }

    // Matching Aether Eclipse Floating Context Menu for the Widget
    public class WidgetMenuRow
    {
        public string Kind; // "slider", "toggle", "action", "sep"
        public string Text;
        public string Glyph;
        public bool IsDanger;
        public Func<bool> GetChecked;
        public Action<bool> OnToggle;
        public Action OnClick;
        public Rectangle Bounds;
    }

    public class WidgetContextMenuForm : Form
    {
        private readonly float _dpi;
        private readonly List<WidgetMenuRow> _rows;
        private readonly Func<int> _getAlpha;
        private readonly Action<int> _setAlpha;
        private int _menuW;
        private int _menuH;
        private int _pad;
        private int _hoverRow = -1;
        private bool _draggingSlider = false;
        private Rectangle _sliderTrackRect;
        private Bitmap _bmp;

        public WidgetContextMenuForm(float dpi, List<WidgetMenuRow> rows, Func<int> getAlpha, Action<int> setAlpha)
        {
            _dpi = dpi;
            _rows = rows;
            _getAlpha = getAlpha;
            _setAlpha = setAlpha;

            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = true;

            _pad = S(10);
            _menuW = S(248);

            int y = _pad + S(8);
            int innerW = _menuW - S(16);
            for (int i = 0; i < _rows.Count; i++)
            {
                int h = (_rows[i].Kind == "slider") ? S(50) : ((_rows[i].Kind == "sep") ? S(9) : S(32));
                _rows[i].Bounds = new Rectangle(_pad + S(8), y, innerW, h);
                y += h;
            }
            _menuH = (y - _pad) + S(8);
            Size = new Size(_menuW + _pad * 2, _menuH + _pad * 2);

            MouseMove += OnMove;
            MouseDown += OnDown;
            MouseUp += delegate { if (_draggingSlider) { _draggingSlider = false; Capture = false; } };
            MouseLeave += delegate { if (!_draggingSlider && _hoverRow != -1) { _hoverRow = -1; Render(); } };
            KeyDown += delegate(object s, KeyEventArgs e) { if (e.KeyCode == Keys.Escape) Close(); };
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

        public void ShowAt(Point pt)
        {
            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            int x = pt.X - _pad;
            int y = pt.Y - _pad;
            if (x + _menuW + _pad > wa.Right - S(6)) x = pt.X - _menuW - _pad;
            if (y + _menuH + _pad > wa.Bottom - S(6)) y = pt.Y - _menuH - _pad;
            if (x < wa.Left - _pad + S(6)) x = wa.Left - _pad + S(6);
            if (y < wa.Top - _pad + S(6)) y = wa.Top - _pad + S(6);
            Bounds = new Rectangle(x, y, Width, Height);
            Show();
            Render();
            Win32.SetForegroundWindow(Handle);
            Focus();
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            if (_bmp != null) { _bmp.Dispose(); _bmp = null; }
            base.OnFormClosed(e);
        }

        private void Render()
        {
            if (!IsHandleCreated) return;
            if (_bmp == null || _bmp.Width != Width || _bmp.Height != Height)
            {
                if (_bmp != null) _bmp.Dispose();
                _bmp = new Bitmap(Width, Height, PixelFormat.Format32bppPArgb);
            }

            using (Graphics g = Graphics.FromImage(_bmp))
            {
                g.CompositingMode = CompositingMode.SourceCopy;
                g.Clear(Color.Transparent);
                g.CompositingMode = CompositingMode.SourceOver;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;

                Rectangle card = new Rectangle(_pad, _pad, _menuW, _menuH);
                int rad = S(12);
                for (int i = 3; i >= 1; i--)
                {
                    int sp = S(i * 2.0f);
                    Rectangle sr = new Rectangle(card.X - sp / 2, card.Y + S(i), card.Width + sp, card.Height + sp / 2);
                    using (GraphicsPath p = RoundRect(sr, rad + sp / 2))
                    using (SolidBrush sb = new SolidBrush(Color.FromArgb(26, 3, 2, 10)))
                        g.FillPath(sb, p);
                }

                // Liquid Glass menu panel
                using (GraphicsPath cp = RoundRect(card, rad))
                {
                    using (LinearGradientBrush baseScrim = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.Right, card.Bottom),
                        Color.FromArgb(175, 22, 28, 38), Color.FromArgb(192, 14, 18, 26)))
                        g.FillPath(baseScrim, cp);

                    using (LinearGradientBrush glassFrost = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.X, card.Bottom),
                        Color.FromArgb(52, 255, 255, 255), Color.FromArgb(12, 220, 238, 255)))
                        g.FillPath(glassFrost, cp);

                    using (LinearGradientBrush rimGrad = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.Right, card.Bottom),
                        Color.FromArgb(185, 255, 255, 255), Color.FromArgb(75, 210, 235, 255)))
                    using (Pen pen = new Pen(rimGrad, S(1.15f)))
                        g.DrawPath(pen, cp);
                }

                using (Font fMain = new Font("Segoe UI", 8.8f, FontStyle.Regular))
                using (Font fBold = new Font("Segoe UI Semibold", 8.8f, FontStyle.Regular))
                using (Font fSmall = new Font("Segoe UI Semibold", 7.8f, FontStyle.Regular))
                using (Font fGlyph = new Font("Segoe UI Symbol", 9.0f, FontStyle.Regular))
                using (StringFormat sfL = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center, FormatFlags = StringFormatFlags.NoWrap })
                using (StringFormat sfC = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center, FormatFlags = StringFormatFlags.NoWrap })
                {
                    for (int i = 0; i < _rows.Count; i++)
                    {
                        WidgetMenuRow r = _rows[i];
                        bool hov = (i == _hoverRow);

                        if (r.Kind == "sep")
                        {
                            int ly = r.Bounds.Y + r.Bounds.Height / 2;
                            using (Pen p = new Pen(Color.FromArgb(30, 210, 195, 255), 1.0f))
                                g.DrawLine(p, r.Bounds.X + S(6), ly, r.Bounds.Right - S(6), ly);
                        }
                        else if (r.Kind == "slider")
                        {
                            int alpha = _getAlpha();
                            int pct = Math.Max(0, Math.Min(100, (int)Math.Round(((alpha - 30) / 200.0) * 100.0)));
                            using (SolidBrush tb = new SolidBrush(Color.FromArgb(242, 246, 255)))
                                g.DrawString("Щільність скла", fBold, tb, new RectangleF(r.Bounds.X + S(8), r.Bounds.Y + S(3), r.Bounds.Width - S(58), S(18)), sfL);
                            Rectangle br = new Rectangle(r.Bounds.Right - S(46), r.Bounds.Y + S(3), S(38), S(18));
                            using (GraphicsPath bp = RoundRect(br, S(5)))
                            using (SolidBrush bb = new SolidBrush(Color.FromArgb(46, 255, 255, 255)))
                            using (SolidBrush bt = new SolidBrush(Color.FromArgb(245, 250, 255)))
                            {
                                g.FillPath(bb, bp);
                                g.DrawString(pct + "%", fSmall, bt, br, sfC);
                            }

                            int ty = r.Bounds.Y + S(31);
                            int th = S(6);
                            _sliderTrackRect = new Rectangle(r.Bounds.X + S(10), ty, r.Bounds.Width - S(20), th);
                            using (GraphicsPath tp = RoundRect(_sliderTrackRect, th / 2))
                            using (SolidBrush tb = new SolidBrush(Color.FromArgb(48, 255, 255, 255)))
                                g.FillPath(tb, tp);

                            int fw = Math.Max(th, (int)Math.Round(_sliderTrackRect.Width * (pct / 100.0)));
                            Rectangle fr = new Rectangle(_sliderTrackRect.X, ty, fw, th);
                            using (GraphicsPath fp = RoundRect(fr, th / 2))
                            using (LinearGradientBrush fb = new LinearGradientBrush(
                                new Point(_sliderTrackRect.X, ty), new Point(_sliderTrackRect.Right, ty),
                                Color.FromArgb(190, 220, 240, 255), Color.FromArgb(245, 255, 255, 255)))
                                g.FillPath(fb, fp);

                            int td = S(13);
                            int tx = _sliderTrackRect.X + (int)Math.Round((_sliderTrackRect.Width - td) * (pct / 100.0));
                            Rectangle tr = new Rectangle(tx, ty + (th - td) / 2, td, td);
                            using (SolidBrush thb = new SolidBrush(Color.FromArgb(255, 255, 255, 255)))
                            using (Pen thp = new Pen(Color.FromArgb(160, 190, 225, 255), S(1.4f)))
                            {
                                g.FillEllipse(thb, tr);
                                g.DrawEllipse(thp, tr);
                            }
                        }
                        else
                        {
                            if (hov)
                            {
                                Color hc = r.IsDanger ? Color.FromArgb(46, 244, 63, 94) : Color.FromArgb(30, 210, 195, 255);
                                using (GraphicsPath hp = RoundRect(r.Bounds, S(7)))
                                using (SolidBrush hb = new SolidBrush(hc))
                                    g.FillPath(hb, hp);
                            }
                            int tx = r.Bounds.X + S(8);
                            if (!string.IsNullOrEmpty(r.Glyph))
                            {
                                Color gc = r.IsDanger ? Color.FromArgb(251, 113, 133) : Color.FromArgb(190, 170, 235);
                                using (SolidBrush gb = new SolidBrush(gc))
                                    g.DrawString(r.Glyph, fGlyph, gb, new RectangleF(r.Bounds.X + S(6), r.Bounds.Y, S(20), r.Bounds.Height), sfC);
                                tx = r.Bounds.X + S(29);
                            }
                            Color tc = r.IsDanger ? Color.FromArgb(244, 128, 146) : Color.FromArgb(234, 230, 245);
                            int rp = (r.Kind == "toggle") ? S(44) : S(8);
                            using (SolidBrush tb = new SolidBrush(tc))
                                g.DrawString(r.Text, fMain, tb, new RectangleF(tx, r.Bounds.Y, r.Bounds.Right - tx - rp, r.Bounds.Height), sfL);

                            if (r.Kind == "toggle")
                            {
                                bool on = r.GetChecked();
                                int swW = S(30);
                                int swH = S(16);
                                Rectangle sr = new Rectangle(r.Bounds.Right - S(8) - swW, r.Bounds.Y + (r.Bounds.Height - swH) / 2, swW, swH);
                                using (GraphicsPath sp = RoundRect(sr, swH / 2))
                                using (SolidBrush sb = new SolidBrush(on ? Color.FromArgb(235, 245, 169, 66) : Color.FromArgb(46, 210, 195, 255)))
                                    g.FillPath(sb, sp);
                                int kd = swH - S(4);
                                int kx = on ? (sr.Right - kd - S(2)) : (sr.X + S(2));
                                using (SolidBrush kb = new SolidBrush(on ? Color.FromArgb(16, 12, 26) : Color.FromArgb(220, 215, 235)))
                                    g.FillEllipse(kb, kx, sr.Y + S(2), kd, kd);
                            }
                        }
                    }
                }
            }

            Win32.SetLayeredBitmap(Handle, _bmp, Left, Top);
        }

        private void UpdateSlider(int mx)
        {
            if (_sliderTrackRect.Width <= 0) return;
            double ratio = Math.Max(0.0, Math.Min(1.0, (double)(mx - _sliderTrackRect.X) / _sliderTrackRect.Width));
            int alpha = Math.Max(30, Math.Min(230, (int)Math.Round(30 + ratio * 200.0)));
            _setAlpha(alpha);
            Render();
        }

        private void OnMove(object s, MouseEventArgs e)
        {
            if (_draggingSlider) { UpdateSlider(e.X); return; }
            int f = -1;
            for (int i = 0; i < _rows.Count; i++)
                if (_rows[i].Bounds.Contains(e.Location)) { f = i; break; }
            if (f != _hoverRow) { _hoverRow = f; Render(); }
        }

        private void OnDown(object s, MouseEventArgs e)
        {
            if (e.Button != MouseButtons.Left) return;
            for (int i = 0; i < _rows.Count; i++)
            {
                WidgetMenuRow r = _rows[i];
                if (!r.Bounds.Contains(e.Location)) continue;
                if (r.Kind == "slider") { _draggingSlider = true; Capture = true; UpdateSlider(e.X); return; }
                if (r.Kind == "toggle") { r.OnToggle(!r.GetChecked()); Render(); return; }
                if (r.Kind == "action") { Action a = r.OnClick; Close(); if (a != null) a(); return; }
            }
        }

        public static GraphicsPath RoundRect(Rectangle r, int radius)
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

    public class MediaWidgetForm : Form
    {
        private const int HOTKEY_ID = 9055;
        private const string RUN_REG_KEY = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string RUN_VALUE_NAME = "AetherMediaWidget";

        private readonly uint _toggleMsg;
        private readonly string _cfgPath;
        private readonly SmtcBridge _smtc = new SmtcBridge();

        private WidgetConfig _cfg;
        private float _dpi = 2.0f;
        private int _shadowPad;
        private int _cardW;
        private int _cardH;

        private Bitmap _backBuffer;
        private Bitmap _coverBmp;
        private string _coverTrackKey = "";
        private Color _coverAccent = Color.FromArgb(245, 169, 66);

        private MediaSnapshot _snap = new MediaSnapshot
        {
            HasSession = false,
            Title = "Немає активного треку",
            Artist = "Запусти Spotify або музику в браузері",
            SourceApp = "AETHER PLAYER",
            IsPlaying = false,
            SnapshotUtc = DateTime.UtcNow
        };

        private int _hoverBtn = 0; // 0=none, 1=prev, 2=play, 3=next, 4=hide
        private Rectangle _btnPrev, _btnPlay, _btnNext, _btnHide;

        private bool _dragging = false;
        private Point _dragStartScreen;
        private Point _dragOrigFormPos;

        private float _eqPhase = 0f;
        private float _marqueeOffset = 0f;
        private int _marqueeWait = 45;
        private bool _pollInFlight = false;

        private System.Windows.Forms.Timer _pollTimer;
        private System.Windows.Forms.Timer _animTimer;
        private NotifyIcon _tray;

        private Win32.WinEventDelegate _winEventProc;
        private IntPtr _hookFg = IntPtr.Zero;
        private IntPtr _hookMinMax = IntPtr.Zero;
        private IntPtr _hookShowHide = IntPtr.Zero;
        private IntPtr _hookLoc = IntPtr.Zero;
        private System.Windows.Forms.Timer _visDebounce;
        private bool _isAutoHiddenByApp = false;

        public MediaWidgetForm(uint toggleMsg)
        {
            _toggleMsg = toggleMsg;
            _cfgPath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "widget_config.json");
            LoadConfig();

            using (Graphics g = Graphics.FromHwnd(IntPtr.Zero))
            {
                _dpi = g.DpiX / 96.0f;
            }

            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            StartPosition = FormStartPosition.Manual;
            TopMost = _cfg.AlwaysOnTop;
            Text = "Aether Media Widget";

            UpdateDimensions();
            ApplyInitialPosition();
            SetupTray();

            MouseMove += OnWidgetMouseMove;
            MouseDown += OnWidgetMouseDown;
            MouseUp += OnWidgetMouseUp;
            MouseLeave += delegate
            {
                if (!_dragging && _hoverBtn != 0)
                {
                    _hoverBtn = 0;
                    RenderWidget();
                }
            };

            // Poll Windows SMTC on a background thread every 900ms (0 UI stall!)
            _pollTimer = new System.Windows.Forms.Timer { Interval = 900 };
            _pollTimer.Tick += delegate { TriggerAsyncPoll(); };

            // Gentle 20fps animation timer ONLY runs while music is actually playing!
            _animTimer = new System.Windows.Forms.Timer { Interval = 55 };
            _animTimer.Tick += delegate
            {
                if (_cfg.IsHidden || _isAutoHiddenByApp) return;
                if (_snap.IsPlaying)
                {
                    _eqPhase += 0.28f;
                    if (_marqueeWait > 0) _marqueeWait--;
                    else _marqueeOffset += 1.3f;
                    RenderWidget();
                }
            };
        }

        private int S(float v) { return (int)Math.Round(v * _dpi); }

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

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Win32.RegisterHotKey(Handle, HOTKEY_ID, Win32.MOD_ALT, Win32.VK_M);
        }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            SetupDesktopHooks();
            UpdateDesktopVisibilityNow();
            TriggerAsyncPoll();
            _pollTimer.Start();
            _animTimer.Start();
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            if (IsHandleCreated) Win32.UnregisterHotKey(Handle, HOTKEY_ID);
            UnhookDesktopHooks();
            if (_pollTimer != null) _pollTimer.Stop();
            if (_animTimer != null) _animTimer.Stop();
            if (_tray != null) { _tray.Visible = false; _tray.Dispose(); }
            if (_backBuffer != null) { _backBuffer.Dispose(); _backBuffer = null; }
            if (_coverBmp != null) { _coverBmp.Dispose(); _coverBmp = null; }
            base.OnFormClosed(e);
        }

        private void SetupDesktopHooks()
        {
            _visDebounce = new System.Windows.Forms.Timer { Interval = 65 };
            _visDebounce.Tick += delegate
            {
                _visDebounce.Stop();
                UpdateDesktopVisibilityNow();
            };

            _winEventProc = new Win32.WinEventDelegate(OnWinEvent);
            uint flags = Win32.WINEVENT_OUTOFCONTEXT | Win32.WINEVENT_SKIPOWNPROCESS;
            _hookFg = Win32.SetWinEventHook(0x0003, 0x0003, IntPtr.Zero, _winEventProc, 0, 0, flags);
            _hookMinMax = Win32.SetWinEventHook(0x0016, 0x0017, IntPtr.Zero, _winEventProc, 0, 0, flags);
            _hookShowHide = Win32.SetWinEventHook(0x8002, 0x8003, IntPtr.Zero, _winEventProc, 0, 0, flags);
            _hookLoc = Win32.SetWinEventHook(0x800B, 0x800B, IntPtr.Zero, _winEventProc, 0, 0, flags);
        }

        private void UnhookDesktopHooks()
        {
            if (_hookFg != IntPtr.Zero) { Win32.UnhookWinEvent(_hookFg); _hookFg = IntPtr.Zero; }
            if (_hookMinMax != IntPtr.Zero) { Win32.UnhookWinEvent(_hookMinMax); _hookMinMax = IntPtr.Zero; }
            if (_hookShowHide != IntPtr.Zero) { Win32.UnhookWinEvent(_hookShowHide); _hookShowHide = IntPtr.Zero; }
            if (_hookLoc != IntPtr.Zero) { Win32.UnhookWinEvent(_hookLoc); _hookLoc = IntPtr.Zero; }
        }

        private void OnWinEvent(IntPtr hHook, uint evType, IntPtr hwnd, int idObj, int idChild, uint thr, uint time)
        {
            if (idObj != 0 || hwnd == IntPtr.Zero || _dragging) return;
            if (_visDebounce != null)
            {
                _visDebounce.Stop();
                _visDebounce.Start();
            }
        }

        public void UpdateDesktopVisibilityNow()
        {
            if (!IsHandleCreated) return;
            if (_cfg.IsHidden)
            {
                _isAutoHiddenByApp = false;
                Win32.ShowWindow(Handle, 0 /* SW_HIDE */);
                return;
            }
            if (_cfg.AlwaysOnTop)
            {
                _isAutoHiddenByApp = false;
                Win32.SetWindowPos(Handle, Win32.HWND_TOPMOST, Left, Top, Width, Height, Win32.SWP_NOACTIVATE | Win32.SWP_SHOWWINDOW);
                RenderWidget();
                return;
            }

            Rectangle cardScreen = new Rectangle(Left + _shadowPad, Top + _shadowPad, _cardW, _cardH);
            bool clear = Win32.IsWidgetAreaClear(Handle, cardScreen);
            bool wasHidden = _isAutoHiddenByApp;
            _isAutoHiddenByApp = !clear;
            if (clear)
            {
                Win32.SetWindowPos(Handle, Win32.HWND_TOPMOST, Left, Top, Width, Height, Win32.SWP_NOACTIVATE | Win32.SWP_SHOWWINDOW);
                RenderWidget();
                if (wasHidden) TriggerAsyncPoll();
            }
            else
            {
                Win32.ShowWindow(Handle, 0 /* SW_HIDE */);
            }
        }

        protected override void WndProc(ref Message m)
        {
            if (m.Msg == Win32.WM_HOTKEY && m.WParam.ToInt64() == HOTKEY_ID)
            {
                ToggleVisibility();
                return;
            }
            if (_toggleMsg != 0 && (uint)m.Msg == _toggleMsg)
            {
                ToggleVisibility();
                return;
            }
            base.WndProc(ref m);
        }

        private void SetupTray()
        {
            _tray = new NotifyIcon();
            _tray.Text = "Aether Media Widget (Alt + M)";
            _tray.Icon = BuildTrayIcon();
            _tray.Visible = true;
            _tray.MouseClick += delegate(object s, MouseEventArgs e)
            {
                if (e.Button == MouseButtons.Left) ToggleVisibility();
            };

            ContextMenuStrip tm = new ContextMenuStrip();
            tm.Items.Add("Показати / Сховати віджет (Alt + M)", null, delegate { ToggleVisibility(); });
            tm.Items.Add("Скинути позицію (правий нижній кут)", null, delegate
            {
                _cfg.HasCustomPos = false;
                _cfg.IsHidden = false;
                ApplyInitialPosition();
                SaveConfig();
                Win32.ShowWindow(Handle, 4);
                ApplyZOrder();
                RenderWidget();
            });
            tm.Items.Add(new ToolStripSeparator());
            tm.Items.Add("Вийти з віджета", null, delegate { Application.Exit(); });
            _tray.ContextMenuStrip = tm;
        }

        private static Icon BuildTrayIcon()
        {
            using (Bitmap bmp = new Bitmap(32, 32, PixelFormat.Format32bppArgb))
            {
                using (Graphics g = Graphics.FromImage(bmp))
                {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    using (SolidBrush bg = new SolidBrush(Color.FromArgb(255, 18, 14, 30)))
                        g.FillEllipse(bg, 1, 1, 30, 30);
                    using (Pen ring = new Pen(Color.FromArgb(255, 245, 169, 66), 2.5f))
                        g.DrawEllipse(ring, 3, 3, 26, 26);
                    using (SolidBrush tri = new SolidBrush(Color.FromArgb(255, 245, 169, 66)))
                    {
                        Point[] pts = new Point[] { new Point(13, 10), new Point(23, 16), new Point(13, 22) };
                        g.FillPolygon(tri, pts);
                    }
                }
                IntPtr hIcon = bmp.GetHicon();
                return Icon.FromHandle(hIcon);
            }
        }

        private void UpdateDimensions()
        {
            _shadowPad = S(14);
            _cardW = _cfg.CompactMode ? S(286) : S(346);
            _cardH = _cfg.CompactMode ? S(64) : S(116);
            Size = new Size(_cardW + _shadowPad * 2, _cardH + _shadowPad * 2);
        }

        private void ApplyInitialPosition()
        {
            Rectangle wa = Screen.PrimaryScreen.WorkingArea;
            if (_cfg.HasCustomPos)
            {
                int x = Math.Max(wa.Left - _shadowPad, Math.Min(wa.Right - _cardW - _shadowPad, _cfg.PosX));
                int y = Math.Max(wa.Top - _shadowPad, Math.Min(wa.Bottom - _cardH - _shadowPad, _cfg.PosY));
                Location = new Point(x, y);
            }
            else
            {
                int x = wa.Right - _cardW - _shadowPad - S(22);
                int y = wa.Bottom - _cardH - _shadowPad - S(22);
                Location = new Point(x, y);
            }
        }

        private void ApplyZOrder()
        {
            UpdateDesktopVisibilityNow();
        }

        public void ToggleVisibility()
        {
            _cfg.IsHidden = !_cfg.IsHidden;
            SaveConfig();
            UpdateDesktopVisibilityNow();
            if (!_cfg.IsHidden) TriggerAsyncPoll();
        }

        private void TriggerAsyncPoll()
        {
            if (_pollInFlight || _cfg.IsHidden || _isAutoHiddenByApp) return;
            _pollInFlight = true;
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    MediaSnapshot next = _smtc.Poll();
                    if (IsHandleCreated && !IsDisposed)
                    {
                        BeginInvoke(new Action(delegate
                        {
                            ApplySnapshot(next);
                        }));
                    }
                }
                catch { }
                finally { _pollInFlight = false; }
            });
        }

        private void ApplySnapshot(MediaSnapshot next)
        {
            bool trackChanged = (next.TrackKey != _snap.TrackKey);
            _snap = next;

            if (trackChanged)
            {
                _marqueeOffset = 0f;
                _marqueeWait = 45;
                UpdateCoverBitmap(next.TrackKey, next.ThumbBytes);
            }
            else if (_coverBmp == null && next.ThumbBytes != null)
            {
                UpdateCoverBitmap(next.TrackKey, next.ThumbBytes);
            }

            if (!_cfg.IsHidden) RenderWidget();
        }

        private void UpdateCoverBitmap(string key, byte[] bytes)
        {
            _coverTrackKey = key ?? "";
            if (_coverBmp != null) { _coverBmp.Dispose(); _coverBmp = null; }
            _coverAccent = Color.FromArgb(245, 169, 66);

            if (bytes == null || bytes.Length == 0) return;
            try
            {
                using (MemoryStream ms = new MemoryStream(bytes))
                using (Bitmap raw = new Bitmap(ms))
                {
                    int sz = S(78);
                    Bitmap resized = new Bitmap(sz, sz, PixelFormat.Format32bppArgb);
                    using (Graphics g = Graphics.FromImage(resized))
                    {
                        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        g.SmoothingMode = SmoothingMode.AntiAlias;
                        // Center-crop square
                        int minSide = Math.Min(raw.Width, raw.Height);
                        int sx = (raw.Width - minSide) / 2;
                        int sy = (raw.Height - minSide) / 2;
                        g.DrawImage(raw, new Rectangle(0, 0, sz, sz), new Rectangle(sx, sy, minSide, minSide), GraphicsUnit.Pixel);
                    }
                    _coverBmp = resized;
                    _coverAccent = ExtractAccentColor(resized);
                }
            }
            catch { }
        }

        private static Color ExtractAccentColor(Bitmap bmp)
        {
            long rSum = 0, gSum = 0, bSum = 0, count = 0;
            int step = Math.Max(1, bmp.Width / 12);
            for (int y = 0; y < bmp.Height; y += step)
            {
                for (int x = 0; x < bmp.Width; x += step)
                {
                    Color c = bmp.GetPixel(x, y);
                    int max = Math.Max(c.R, Math.Max(c.G, c.B));
                    int min = Math.Min(c.R, Math.Min(c.G, c.B));
                    if (max < 45) continue;
                    int weight = 1 + (max - min) / 28;
                    rSum += c.R * weight;
                    gSum += c.G * weight;
                    bSum += c.B * weight;
                    count += weight;
                }
            }
            if (count == 0) return Color.FromArgb(245, 169, 66);
            int r = (int)Math.Min(255, Math.Max(90, rSum / count));
            int g = (int)Math.Min(255, Math.Max(70, gSum / count));
            int b = (int)Math.Min(255, Math.Max(90, bSum / count));
            return Color.FromArgb(r, g, b);
        }

        private void RenderWidget()
        {
            if (!IsHandleCreated || _cfg.IsHidden || _isAutoHiddenByApp) return;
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

                Rectangle card = new Rectangle(_shadowPad, _shadowPad, _cardW, _cardH);
                int rad = _cfg.CompactMode ? S(22) : S(24);

                // Soft floating glass ambient shadow (light & airy, not heavy mud)
                for (int i = 4; i >= 1; i--)
                {
                    int sp = S(i * 2.5f);
                    Rectangle sr = new Rectangle(card.X - sp / 2, card.Y + S(i * 1.4f), card.Width + sp, card.Height + sp / 2);
                    using (GraphicsPath p = WidgetContextMenuForm.RoundRect(sr, rad + sp / 2))
                    using (SolidBrush sb = new SolidBrush(Color.FromArgb(14, 4, 8, 16)))
                        g.FillPath(sb, p);
                }

                // True Liquid Glass Body (luminous translucent crystal lens + specular refraction rims)
                int baseA = Math.Max(30, Math.Min(230, _cfg.CardAlpha));
                int tintA = Math.Max(22, Math.Min(155, (int)(baseA * 0.68)));
                int sheenTopA = Math.Max(42, Math.Min(120, (int)(baseA * 0.58) + 24));
                int sheenBotA = Math.Max(18, Math.Min(65, (int)(baseA * 0.28) + 8));

                using (GraphicsPath cardPath = WidgetContextMenuForm.RoundRect(card, rad))
                {
                    g.SetClip(cardPath);

                    // 1. Subtle neutral-cool adaptive glass scrim (keeps white text readable on bright fog OR dark trees)
                    using (LinearGradientBrush scrim = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.Right, card.Bottom),
                        Color.FromArgb(tintA, 18, 24, 34), Color.FromArgb(Math.Min(210, tintA + 22), 10, 15, 22)))
                    {
                        g.FillRectangle(scrim, card);
                    }

                    // 2. Dynamic liquid album-art chromatic refraction aura
                    int glowA = Math.Max(20, Math.Min(72, (int)(baseA * 0.34) + 12));
                    using (GraphicsPath gp = new GraphicsPath())
                    {
                        gp.AddEllipse(card.X - S(35), card.Y - S(35), S(210), card.Height + S(70));
                        using (PathGradientBrush pgb = new PathGradientBrush(gp))
                        {
                            pgb.CenterColor = Color.FromArgb(glowA, _coverAccent.R, _coverAccent.G, _coverAccent.B);
                            pgb.SurroundColors = new Color[] { Color.FromArgb(0, _coverAccent.R, _coverAccent.G, _coverAccent.B) };
                            g.FillPath(pgb, gp);
                        }
                    }

                    // 3. Curved convex liquid-glass surface gradient (bright top-left dome -> clear middle -> subtle caustic bounce at bottom)
                    using (LinearGradientBrush liquidGrad = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.X, card.Bottom),
                        Color.FromArgb(sheenTopA, 255, 255, 255), Color.FromArgb(sheenBotA, 220, 240, 255)))
                    {
                        ColorBlend cb = new ColorBlend();
                        cb.Positions = new float[] { 0.0f, 0.28f, 0.72f, 1.0f };
                        cb.Colors = new Color[]
                        {
                            Color.FromArgb(sheenTopA, 255, 255, 255),
                            Color.FromArgb(Math.Max(10, sheenTopA / 4), 245, 252, 255),
                            Color.FromArgb(Math.Max(6, sheenBotA / 3), 235, 245, 255),
                            Color.FromArgb(sheenBotA, 225, 242, 255)
                        };
                        liquidGrad.InterpolationColors = cb;
                        g.FillRectangle(liquidGrad, card);
                    }

                    // 4. Glossy top liquid meniscus specular highlight strip
                    Rectangle glossArc = new Rectangle(card.X + S(10), card.Y + S(1), card.Width - S(20), S(22));
                    using (GraphicsPath glossPath = WidgetContextMenuForm.RoundRect(glossArc, S(11)))
                    using (LinearGradientBrush glossBrush = new LinearGradientBrush(
                        new Point(glossArc.X, glossArc.Y), new Point(glossArc.X, glossArc.Bottom),
                        Color.FromArgb(62, 255, 255, 255), Color.FromArgb(0, 255, 255, 255)))
                    {
                        g.FillPath(glossBrush, glossPath);
                    }

                    if (_cfg.CompactMode) DrawCompactContent(g, card);
                    else DrawFullContent(g, card);

                    g.ResetClip();

                    // 5. Inner caustic dispersion rim (1px inset translucent light ring)
                    Rectangle innerCard = new Rectangle(card.X + 1, card.Y + 1, card.Width - 2, card.Height - 2);
                    using (GraphicsPath innerPath = WidgetContextMenuForm.RoundRect(innerCard, Math.Max(4, rad - 1)))
                    using (LinearGradientBrush innerRim = new LinearGradientBrush(
                        new Point(innerCard.X, innerCard.Bottom), new Point(innerCard.Right, innerCard.Y),
                        Color.FromArgb(54, 195, 235, 255), Color.FromArgb(95, 255, 255, 255)))
                    using (Pen innerPen = new Pen(innerRim, S(1.0f)))
                    {
                        g.DrawPath(innerPen, innerPath);
                    }

                    // 6. Signature Liquid Glass outer specular refraction border (bright top-left & bottom-right highlights!)
                    using (LinearGradientBrush outerRim = new LinearGradientBrush(
                        new Point(card.X, card.Y), new Point(card.Right, card.Bottom),
                        Color.FromArgb(220, 255, 255, 255), Color.FromArgb(165, 235, 248, 255)))
                    {
                        ColorBlend rb = new ColorBlend();
                        rb.Positions = new float[] { 0.0f, 0.35f, 0.65f, 1.0f };
                        rb.Colors = new Color[]
                        {
                            Color.FromArgb(225, 255, 255, 255),
                            Color.FromArgb(52, 220, 238, 255),
                            Color.FromArgb(46, 200, 228, 255),
                            Color.FromArgb(185, 255, 255, 255)
                        };
                        outerRim.InterpolationColors = rb;
                        using (Pen borderPen = new Pen(outerRim, S(1.35f)))
                            g.DrawPath(borderPen, cardPath);
                    }
                }
            }

            Win32.SetLayeredBitmap(Handle, _backBuffer, Left, Top);
        }

        private void DrawFullContent(Graphics g, Rectangle card)
        {
            // 1. Rounded album art
            int artSz = S(76);
            Rectangle artR = new Rectangle(card.X + S(16), card.Y + S(16), artSz, artSz);
            DrawAlbumArt(g, artR, S(12));

            // 2. Hide button (subtle top-right '—')
            _btnHide = new Rectangle(card.Right - S(30), card.Y + S(10), S(20), S(20));
            if (_hoverBtn == 4)
            {
                using (SolidBrush hb = new SolidBrush(Color.FromArgb(36, 255, 255, 255)))
                    g.FillEllipse(hb, _btnHide);
            }
            using (Pen hp = new Pen(_hoverBtn == 4 ? Color.FromArgb(245, 240, 255) : Color.FromArgb(115, 195, 185, 225), S(1.6f)))
                g.DrawLine(hp, _btnHide.X + S(5), _btnHide.Y + S(10), _btnHide.Right - S(5), _btnHide.Y + S(10));

            // 3. Source badge + live mini equalizer bars
            int infoX = artR.Right + S(14);
            int infoW = card.Right - infoX - S(16);

            using (Font fBadge = new Font("Segoe UI Semibold", 7.2f, FontStyle.Regular))
            using (Font fTitle = new Font("Segoe UI Semibold", 10.2f, FontStyle.Regular))
            using (Font fArtist = new Font("Segoe UI", 8.6f, FontStyle.Regular))
            using (StringFormat sfL = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center, Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap })
            {
                // Equalizer bars
                int eqX = infoX;
                int eqBaseY = card.Y + S(27);
                for (int b = 0; b < 3; b++)
                {
                    float hFrac = _snap.IsPlaying
                        ? (0.35f + 0.65f * (float)Math.Abs(Math.Sin(_eqPhase + b * 1.15f)))
                        : 0.28f;
                    int bh = Math.Max(S(3), (int)Math.Round(S(10) * hFrac));
                    using (SolidBrush eb = new SolidBrush(_snap.IsPlaying ? Color.FromArgb(240, 255, 255, 255) : Color.FromArgb(145, 225, 238, 255)))
                        g.FillRectangle(eb, eqX + b * S(4), eqBaseY - bh, S(2.4f), bh);
                }

                using (SolidBrush bb = new SolidBrush(Color.FromArgb(215, 232, 245, 255)))
                    g.DrawString(_snap.SourceApp, fBadge, bb, new RectangleF(eqX + S(16), card.Y + S(14), infoW - S(42), S(16)), sfL);

                // Track Title (with subtle dark halo for legibility on any wallpaper + gentle marquee)
                RectangleF titleClip = new RectangleF(infoX, card.Y + S(31), infoW, S(22));
                DrawMarqueeText(g, _snap.Title, fTitle, Color.FromArgb(255, 255, 255, 255), titleClip);

                // Artist
                RectangleF artistR = new RectangleF(infoX, card.Y + S(51), infoW, S(18));
                using (SolidBrush sh = new SolidBrush(Color.FromArgb(115, 5, 10, 18)))
                    g.DrawString(_snap.Artist, fArtist, sh, new RectangleF(artistR.X, artistR.Y + 1.2f, artistR.Width, artistR.Height), sfL);
                using (SolidBrush ab = new SolidBrush(Color.FromArgb(220, 234, 244, 255)))
                    g.DrawString(_snap.Artist, fArtist, ab, artistR, sfL);
            }

            // 4. Controls Row (Prev, Play/Pause, Next) + Time label
            int ctrlY = card.Y + S(73);
            int btnSz = S(26);
            int playSz = S(30);

            _btnPrev = new Rectangle(infoX, ctrlY + S(2), btnSz, btnSz);
            _btnPlay = new Rectangle(_btnPrev.Right + S(8), ctrlY, playSz, playSz);
            _btnNext = new Rectangle(_btnPlay.Right + S(8), ctrlY + S(2), btnSz, btnSz);

            DrawControlButtons(g);

            // Duration / Position text on right of controls
            if (_snap.DurationSec > 1)
            {
                double livePos = GetLivePositionSec();
                string timeTxt = FormatTime(livePos) + " / " + FormatTime(_snap.DurationSec);
                using (Font fTime = new Font("Segoe UI", 7.5f, FontStyle.Regular))
                using (SolidBrush tb = new SolidBrush(Color.FromArgb(142, 168, 160, 196)))
                using (StringFormat sfR = new StringFormat { Alignment = StringAlignment.Far, LineAlignment = StringAlignment.Center })
                    g.DrawString(timeTxt, fTime, tb, new RectangleF(_btnNext.Right + S(4), ctrlY, card.Right - _btnNext.Right - S(20), playSz), sfR);
            }

            // 5. Sleek Progress Bar at bottom
            DrawProgressBar(g, new Rectangle(card.X + S(16), card.Bottom - S(10), card.Width - S(32), S(3.5f)));
        }

        private void DrawCompactContent(Graphics g, Rectangle card)
        {
            int artSz = S(42);
            Rectangle artR = new Rectangle(card.X + S(11), card.Y + (card.Height - artSz) / 2, artSz, artSz);
            DrawAlbumArt(g, artR, S(9));

            int btnSz = S(24);
            int playSz = S(28);
            int rightX = card.Right - S(12);
            _btnHide = Rectangle.Empty;
            _btnNext = new Rectangle(rightX - btnSz, card.Y + (card.Height - btnSz) / 2, btnSz, btnSz);
            _btnPlay = new Rectangle(_btnNext.Left - S(5) - playSz, card.Y + (card.Height - playSz) / 2, playSz, playSz);
            _btnPrev = new Rectangle(_btnPlay.Left - S(5) - btnSz, card.Y + (card.Height - btnSz) / 2, btnSz, btnSz);

            DrawControlButtons(g);

            int textX = artR.Right + S(10);
            int textW = _btnPrev.Left - textX - S(8);
            using (Font fTitle = new Font("Segoe UI Semibold", 9.0f, FontStyle.Regular))
            using (Font fArtist = new Font("Segoe UI", 7.8f, FontStyle.Regular))
            using (StringFormat sfL = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center, Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap })
            {
                DrawMarqueeText(g, _snap.Title, fTitle, Color.FromArgb(246, 244, 252), new RectangleF(textX, card.Y + S(12), textW, S(20)));
                using (SolidBrush ab = new SolidBrush(Color.FromArgb(176, 168, 206)))
                    g.DrawString(_snap.Artist, fArtist, ab, new RectangleF(textX, card.Y + S(32), textW, S(16)), sfL);
            }

            DrawProgressBar(g, new Rectangle(card.X + S(12), card.Bottom - S(5), card.Width - S(24), S(2.5f)));
        }

        private void DrawAlbumArt(Graphics g, Rectangle artR, int rad)
        {
            using (GraphicsPath ap = WidgetContextMenuForm.RoundRect(artR, rad))
            {
                Region prevClip = g.Clip;
                g.SetClip(ap, CombineMode.Intersect);
                if (_coverBmp != null)
                {
                    g.DrawImage(_coverBmp, artR);
                }
                else
                {
                    using (LinearGradientBrush fb = new LinearGradientBrush(
                        new Point(artR.X, artR.Y), new Point(artR.Right, artR.Bottom),
                        Color.FromArgb(85, 255, 255, 255), Color.FromArgb(28, 195, 225, 255)))
                        g.FillRectangle(fb, artR);
                    using (Font fn = new Font("Segoe UI Symbol", _cfg.CompactMode ? 14f : 22f, FontStyle.Regular))
                    using (SolidBrush nb = new SolidBrush(Color.FromArgb(230, 255, 255, 255)))
                    using (StringFormat sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
                        g.DrawString("♫", fn, nb, artR, sf);
                }
                g.Clip = prevClip;
                using (LinearGradientBrush apRim = new LinearGradientBrush(
                    new Point(artR.X, artR.Y), new Point(artR.Right, artR.Bottom),
                    Color.FromArgb(190, 255, 255, 255), Color.FromArgb(75, 220, 240, 255)))
                using (Pen border = new Pen(apRim, S(1.1f)))
                    g.DrawPath(border, ap);
            }
        }

        private void DrawControlButtons(Graphics g)
        {
            // Prev liquid droplet button
            if (_hoverBtn == 1)
            {
                using (SolidBrush hb = new SolidBrush(Color.FromArgb(52, 255, 255, 255)))
                using (Pen hp = new Pen(Color.FromArgb(145, 255, 255, 255), 1.0f))
                {
                    g.FillEllipse(hb, _btnPrev);
                    g.DrawEllipse(hp, _btnPrev);
                }
            }
            DrawSkipIcon(g, _btnPrev, false, _hoverBtn == 1 ? Color.White : Color.FromArgb(232, 242, 255));

            // Play / Pause Liquid Glass Crystal Orb
            using (LinearGradientBrush orbBg = new LinearGradientBrush(
                new Point(_btnPlay.X, _btnPlay.Y), new Point(_btnPlay.X, _btnPlay.Bottom),
                _hoverBtn == 2 ? Color.FromArgb(128, 255, 255, 255) : Color.FromArgb(92, 255, 255, 255),
                _hoverBtn == 2 ? Color.FromArgb(58, 220, 242, 255) : Color.FromArgb(36, 200, 228, 255)))
            {
                g.FillEllipse(orbBg, _btnPlay);
            }
            // Top dome specular reflection inside orb
            Rectangle dome = new Rectangle(_btnPlay.X + S(4), _btnPlay.Y + S(2), _btnPlay.Width - S(8), _btnPlay.Height / 2 - S(2));
            using (LinearGradientBrush domeB = new LinearGradientBrush(
                new Point(dome.X, dome.Y), new Point(dome.X, dome.Bottom),
                Color.FromArgb(115, 255, 255, 255), Color.FromArgb(0, 255, 255, 255)))
            {
                g.FillEllipse(domeB, dome);
            }
            using (LinearGradientBrush orbRim = new LinearGradientBrush(
                new Point(_btnPlay.X, _btnPlay.Y), new Point(_btnPlay.Right, _btnPlay.Bottom),
                Color.FromArgb(225, 255, 255, 255), Color.FromArgb(100, 220, 240, 255)))
            using (Pen orbPen = new Pen(orbRim, S(1.2f)))
            {
                g.DrawEllipse(orbPen, _btnPlay);
            }

            Color glyphCol = Color.White;
            if (_snap.IsPlaying)
            {
                int bw = S(3.2f);
                int bh = S(10.5f);
                int cy = _btnPlay.Y + (_btnPlay.Height - bh) / 2;
                int cx = _btnPlay.X + _btnPlay.Width / 2;
                using (SolidBrush b = new SolidBrush(glyphCol))
                {
                    g.FillRectangle(b, cx - bw - S(1.6f), cy, bw, bh);
                    g.FillRectangle(b, cx + S(1.6f), cy, bw, bh);
                }
            }
            else
            {
                int cx = _btnPlay.X + _btnPlay.Width / 2;
                int cy = _btnPlay.Y + _btnPlay.Height / 2;
                PointF[] tri = new PointF[]
                {
                    new PointF(cx - S(3.0f), cy - S(5.4f)),
                    new PointF(cx + S(5.6f), cy),
                    new PointF(cx - S(3.0f), cy + S(5.4f))
                };
                using (SolidBrush b = new SolidBrush(glyphCol))
                    g.FillPolygon(b, tri);
            }

            // Next liquid droplet button
            if (_hoverBtn == 3)
            {
                using (SolidBrush hb = new SolidBrush(Color.FromArgb(52, 255, 255, 255)))
                using (Pen hp = new Pen(Color.FromArgb(145, 255, 255, 255), 1.0f))
                {
                    g.FillEllipse(hb, _btnNext);
                    g.DrawEllipse(hp, _btnNext);
                }
            }
            DrawSkipIcon(g, _btnNext, true, _hoverBtn == 3 ? Color.White : Color.FromArgb(232, 242, 255));
        }

        private void DrawSkipIcon(Graphics g, Rectangle r, bool isNext, Color col)
        {
            int cx = r.X + r.Width / 2;
            int cy = r.Y + r.Height / 2;
            using (SolidBrush b = new SolidBrush(col))
            {
                if (isNext)
                {
                    PointF[] tri = new PointF[]
                    {
                        new PointF(cx - S(5.0f), cy - S(4.5f)),
                        new PointF(cx + S(2.5f), cy),
                        new PointF(cx - S(5.0f), cy + S(4.5f))
                    };
                    g.FillPolygon(b, tri);
                    g.FillRectangle(b, cx + S(3.0f), cy - S(4.5f), S(2.0f), S(9.0f));
                }
                else
                {
                    PointF[] tri = new PointF[]
                    {
                        new PointF(cx + S(5.0f), cy - S(4.5f)),
                        new PointF(cx - S(2.5f), cy),
                        new PointF(cx + S(5.0f), cy + S(4.5f))
                    };
                    g.FillPolygon(b, tri);
                    g.FillRectangle(b, cx - S(5.0f), cy - S(4.5f), S(2.0f), S(9.0f));
                }
            }
        }

        private void DrawMarqueeText(Graphics g, string text, Font font, Color color, RectangleF bounds)
        {
            if (string.IsNullOrEmpty(text)) return;
            using (StringFormat sf = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center, FormatFlags = StringFormatFlags.NoWrap })
            using (SolidBrush shadow = new SolidBrush(Color.FromArgb(125, 5, 10, 18)))
            using (SolidBrush brush = new SolidBrush(color))
            {
                SizeF sz = g.MeasureString(text, font, 2000, sf);
                if (sz.Width <= bounds.Width)
                {
                    g.DrawString(text, font, shadow, new RectangleF(bounds.X, bounds.Y + 1.3f, bounds.Width, bounds.Height), sf);
                    g.DrawString(text, font, brush, bounds, sf);
                    return;
                }

                Region oldClip = g.Clip;
                g.SetClip(bounds, CombineMode.Intersect);
                float gap = S(36);
                float cycle = sz.Width + gap;
                float off = _marqueeOffset % cycle;
                g.DrawString(text, font, shadow, new RectangleF(bounds.X - off, bounds.Y + 1.3f, sz.Width + 20, bounds.Height), sf);
                g.DrawString(text, font, brush, new RectangleF(bounds.X - off, bounds.Y, sz.Width + 20, bounds.Height), sf);
                g.DrawString(text, font, shadow, new RectangleF(bounds.X - off + cycle, bounds.Y + 1.3f, sz.Width + 20, bounds.Height), sf);
                g.DrawString(text, font, brush, new RectangleF(bounds.X - off + cycle, bounds.Y, sz.Width + 20, bounds.Height), sf);
                g.Clip = oldClip;
            }
        }

        private double GetLivePositionSec()
        {
            double pos = _snap.PositionSec;
            if (_snap.IsPlaying)
            {
                pos += (DateTime.UtcNow - _snap.SnapshotUtc).TotalSeconds;
            }
            if (_snap.DurationSec > 0 && pos > _snap.DurationSec) pos = _snap.DurationSec;
            return Math.Max(0, pos);
        }

        private void DrawProgressBar(Graphics g, Rectangle bar)
        {
            int rad = Math.Max(1, bar.Height / 2);
            using (GraphicsPath tp = WidgetContextMenuForm.RoundRect(bar, rad))
            using (SolidBrush tb = new SolidBrush(Color.FromArgb(48, 255, 255, 255)))
                g.FillPath(tb, tp);

            double frac = (_snap.DurationSec > 1) ? (GetLivePositionSec() / _snap.DurationSec) : 0.0;
            if (frac <= 0.005) return;
            int fw = Math.Max(bar.Height, (int)Math.Round(bar.Width * Math.Min(1.0, frac)));
            Rectangle fr = new Rectangle(bar.X, bar.Y, fw, bar.Height);
            using (GraphicsPath fp = WidgetContextMenuForm.RoundRect(fr, rad))
            using (LinearGradientBrush fb = new LinearGradientBrush(
                new Point(bar.X, bar.Y), new Point(bar.Right, bar.Y),
                Color.FromArgb(195, 215, 240, 255), Color.FromArgb(245, 255, 255, 255)))
                g.FillPath(fb, fp);
        }

        private static string FormatTime(double sec)
        {
            int total = (int)Math.Floor(Math.Max(0, sec));
            int m = total / 60;
            int s = total % 60;
            return m + ":" + (s < 10 ? "0" : "") + s;
        }

        private int HitButton(Point pt)
        {
            if (_btnPlay.Contains(pt)) return 2;
            if (_btnPrev.Contains(pt)) return 1;
            if (_btnNext.Contains(pt)) return 3;
            if (!_btnHide.IsEmpty && _btnHide.Contains(pt)) return 4;
            return 0;
        }

        private void OnWidgetMouseMove(object sender, MouseEventArgs e)
        {
            if (_dragging)
            {
                Point cur = Cursor.Position;
                int nx = _dragOrigFormPos.X + (cur.X - _dragStartScreen.X);
                int ny = _dragOrigFormPos.Y + (cur.Y - _dragStartScreen.Y);
                Rectangle wa = Screen.PrimaryScreen.WorkingArea;
                nx = Math.Max(wa.Left - _shadowPad, Math.Min(wa.Right - _cardW - _shadowPad, nx));
                ny = Math.Max(wa.Top - _shadowPad, Math.Min(wa.Bottom - _cardH - _shadowPad, ny));
                Location = new Point(nx, ny);
                Win32.SetWindowPos(Handle, IntPtr.Zero, nx, ny, 0, 0, Win32.SWP_NOSIZE | Win32.SWP_NOZORDER | Win32.SWP_NOACTIVATE);
                return;
            }

            int h = HitButton(e.Location);
            if (h != _hoverBtn)
            {
                _hoverBtn = h;
                Cursor = (h != 0) ? Cursors.Hand : Cursors.Default;
                RenderWidget();
            }
        }

        private void OnWidgetMouseDown(object sender, MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Right)
            {
                ShowContextMenu(PointToScreen(e.Location));
                return;
            }
            if (e.Button != MouseButtons.Left) return;

            int h = HitButton(e.Location);
            if (h == 1)
            {
                ThreadPool.QueueUserWorkItem(delegate { _smtc.PrevTrack(); Thread.Sleep(180); TriggerAsyncPoll(); });
                return;
            }
            if (h == 2)
            {
                _snap.IsPlaying = !_snap.IsPlaying;
                RenderWidget();
                ThreadPool.QueueUserWorkItem(delegate { _smtc.TogglePlayPause(); Thread.Sleep(180); TriggerAsyncPoll(); });
                return;
            }
            if (h == 3)
            {
                ThreadPool.QueueUserWorkItem(delegate { _smtc.NextTrack(); Thread.Sleep(180); TriggerAsyncPoll(); });
                return;
            }
            if (h == 4)
            {
                ToggleVisibility();
                return;
            }

            _dragging = true;
            _dragStartScreen = Cursor.Position;
            _dragOrigFormPos = Location;
            Capture = true;
        }

        private void OnWidgetMouseUp(object sender, MouseEventArgs e)
        {
            if (_dragging)
            {
                _dragging = false;
                Capture = false;
                _cfg.HasCustomPos = true;
                _cfg.PosX = Left;
                _cfg.PosY = Top;
                SaveConfig();
            }
        }

        private void ShowContextMenu(Point screenPt)
        {
            List<WidgetMenuRow> rows = new List<WidgetMenuRow>();
            rows.Add(new WidgetMenuRow { Kind = "slider" });
            rows.Add(new WidgetMenuRow { Kind = "sep" });
            rows.Add(new WidgetMenuRow
            {
                Kind = "toggle",
                Glyph = "▤",
                Text = "Компактний режим",
                GetChecked = delegate { return _cfg.CompactMode; },
                OnToggle = delegate(bool v)
                {
                    _cfg.CompactMode = v;
                    SaveConfig();
                    UpdateDimensions();
                    ApplyInitialPosition();
                    RenderWidget();
                }
            });
            rows.Add(new WidgetMenuRow
            {
                Kind = "toggle",
                Glyph = "◈",
                Text = "Поверх усіх вікон",
                GetChecked = delegate { return _cfg.AlwaysOnTop; },
                OnToggle = delegate(bool v)
                {
                    _cfg.AlwaysOnTop = v;
                    SaveConfig();
                    TopMost = v;
                    ApplyZOrder();
                }
            });
            rows.Add(new WidgetMenuRow
            {
                Kind = "toggle",
                Glyph = "⚡",
                Text = "Автозапуск із Windows",
                GetChecked = delegate { return IsStartupEnabled(); },
                OnToggle = delegate(bool v) { SetStartupEnabled(v); }
            });
            rows.Add(new WidgetMenuRow { Kind = "sep" });
            rows.Add(new WidgetMenuRow
            {
                Kind = "action",
                Glyph = "—",
                Text = "Сховати в трей (Alt + M)",
                OnClick = delegate { ToggleVisibility(); }
            });
            rows.Add(new WidgetMenuRow
            {
                Kind = "action",
                Glyph = "✕",
                Text = "Закрити віджет",
                IsDanger = true,
                OnClick = delegate { Application.Exit(); }
            });

            WidgetContextMenuForm menu = new WidgetContextMenuForm(
                _dpi,
                rows,
                delegate { return _cfg.CardAlpha; },
                delegate(int newAlpha)
                {
                    _cfg.CardAlpha = newAlpha;
                    SaveConfig();
                    RenderWidget();
                });
            menu.ShowAt(screenPt);
        }

        private void LoadConfig()
        {
            try
            {
                if (File.Exists(_cfgPath))
                {
                    JavaScriptSerializer ser = new JavaScriptSerializer();
                    WidgetConfig c = ser.Deserialize<WidgetConfig>(File.ReadAllText(_cfgPath));
                    if (c != null)
                    {
                        c.CardAlpha = Math.Max(30, Math.Min(230, c.CardAlpha));
                        _cfg = c;
                        return;
                    }
                }
            }
            catch { }
            _cfg = new WidgetConfig();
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

            uint toggleMsg = Win32.RegisterWindowMessage("WM_AETHER_MEDIA_WIDGET_TOGGLE");
            bool createdNew;
            using (Mutex mutex = new Mutex(true, @"Local\AetherMediaWidgetMutex", out createdNew))
            {
                if (!createdNew)
                {
                    Win32.PostMessage(new IntPtr(0xffff), toggleMsg, IntPtr.Zero, IntPtr.Zero);
                    return;
                }
                Application.Run(new MediaWidgetForm(toggleMsg));
            }
        }
    }
}
