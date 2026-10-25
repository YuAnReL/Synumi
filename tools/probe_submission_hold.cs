// Windows research harness. All generated input targets this process's own form.
// It never reads a Codex draft, invokes a Codex control, or contacts a model.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Automation;
using System.Windows.Forms;

public static class WordRefinerSubmissionExperiment
{
    const int KeyboardHook = 13, MouseHook = 14;
    const int KeyDown = 0x100, KeyUp = 0x101, SystemKeyDown = 0x104, SystemKeyUp = 0x105;
    const int LeftDown = 0x201, LeftUp = 0x202;
    static readonly UIntPtr TestMarker = new UIntPtr(0x57524652);
    delegate IntPtr HookProc(int code, IntPtr message, IntPtr data);

    sealed class NativeAssertionFailure : Exception
    {
        public readonly string Diagnostic;
        public NativeAssertionFailure(string diagnostic) { Diagnostic = diagnostic; }
    }

    [StructLayout(LayoutKind.Sequential)] struct PointNative { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct KeyboardEvent
    { public uint Key, Scan, Flags, Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)] struct MouseEvent
    { public PointNative Point; public uint Data, Flags, Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)] struct KeyboardInput
    { public ushort Key, Scan; public uint Flags, Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)] struct MouseInput
    { public int X, Y; public uint Data, Flags, Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Explicit)] struct InputUnion
    { [FieldOffset(0)] public KeyboardInput Keyboard; [FieldOffset(0)] public MouseInput Mouse; }
    [StructLayout(LayoutKind.Sequential)] struct Input
    { public uint Type; public InputUnion Value; }

    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetWindowsHookEx(
        int kind, HookProc callback, IntPtr module, uint thread);
    [DllImport("user32.dll")] static extern bool UnhookWindowsHookEx(IntPtr hook);
    [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(
        IntPtr hook, int code, IntPtr message, IntPtr data);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandle(string name);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out PointNative point);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int metric);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(
        uint count, Input[] input, int size);

    sealed class Gate : IDisposable
    {
        readonly Form window;
        readonly TextBox composer;
        readonly Button send;
        readonly HookProc keyboardCallback, mouseCallback;
        IntPtr keyboard, mouse;
        bool shift, control, alt, suppressMouseUp;
        readonly HashSet<uint> suppressedKeys = new HashSet<uint>();
        public bool Enabled;
        public int KeyboardBlocked, MouseBlocked;
        public Point TaggedClickPoint;
        public Rectangle TaggedClickBounds;

        public Gate(Form target, TextBox input, Button button)
        {
            window = target; composer = input; send = button;
            keyboardCallback = OnKeyboard; mouseCallback = OnMouse;
            keyboard = SetWindowsHookEx(KeyboardHook, keyboardCallback, GetModuleHandle(null), 0);
            mouse = SetWindowsHookEx(MouseHook, mouseCallback, GetModuleHandle(null), 0);
            if (keyboard == IntPtr.Zero || mouse == IntPtr.Zero)
            { Dispose(); throw new InvalidOperationException("Input hooks could not be installed."); }
        }

        IntPtr OnKeyboard(int code, IntPtr message, IntPtr pointer)
        {
            if (code < 0) return CallNextHookEx(keyboard, code, message, pointer);
            KeyboardEvent item = (KeyboardEvent)Marshal.PtrToStructure(pointer, typeof(KeyboardEvent));
            int kind = message.ToInt32();
            bool down = kind == KeyDown || kind == SystemKeyDown;
            bool up = kind == KeyUp || kind == SystemKeyUp;
            // Track only modifiers; never retain or log typed character keys.
            if (item.Key == 0x10 || item.Key == 0xA0 || item.Key == 0xA1) shift = down;
            if (item.Key == 0x11 || item.Key == 0xA2 || item.Key == 0xA3) control = down;
            if (item.Key == 0x12 || item.Key == 0xA4 || item.Key == 0xA5) alt = down;
            bool ownWindow = GetForegroundWindow() == window.Handle;
            // Discard our generated events if focus leaves the test window.
            if (item.Extra.Equals(TestMarker) && !ownWindow) return new IntPtr(1);
            if (up && suppressedKeys.Remove(item.Key)) return new IntPtr(1);
            bool submit = !shift && !control && !alt &&
                ((item.Key == 13 && (composer.Focused || send.Focused)) ||
                 (item.Key == 32 && send.Focused));
            if (Enabled && ownWindow && down && submit)
            {
                suppressedKeys.Add(item.Key); KeyboardBlocked++;
                return new IntPtr(1);
            }
            return CallNextHookEx(keyboard, code, message, pointer);
        }

        IntPtr OnMouse(int code, IntPtr message, IntPtr pointer)
        {
            if (code < 0) return CallNextHookEx(mouse, code, message, pointer);
            MouseEvent item = (MouseEvent)Marshal.PtrToStructure(pointer, typeof(MouseEvent));
            bool ownWindow = GetForegroundWindow() == window.Handle;
            if (item.Extra.Equals(TestMarker) && !ownWindow) return new IntPtr(1);
            int kind = message.ToInt32();
            if (kind == LeftUp && suppressMouseUp)
            { suppressMouseUp = false; return new IntPtr(1); }
            Rectangle bounds = send.RectangleToScreen(send.ClientRectangle);
            if (kind == LeftDown && item.Extra.Equals(TestMarker)) {
                TaggedClickPoint = new Point(item.Point.X, item.Point.Y);
                TaggedClickBounds = bounds;
            }
            if (Enabled && ownWindow && kind == LeftDown && bounds.Contains(item.Point.X, item.Point.Y))
            {
                suppressMouseUp = true; MouseBlocked++;
                return new IntPtr(1);
            }
            return CallNextHookEx(mouse, code, message, pointer);
        }

        public void Dispose()
        {
            if (keyboard != IntPtr.Zero) UnhookWindowsHookEx(keyboard);
            if (mouse != IntPtr.Zero) UnhookWindowsHookEx(mouse);
            keyboard = mouse = IntPtr.Zero;
            GC.KeepAlive(keyboardCallback); GC.KeepAlive(mouseCallback);
        }
    }

    static void Pump(int milliseconds)
    {
        Stopwatch timer = Stopwatch.StartNew();
        do { Application.DoEvents(); Thread.Sleep(5); } while (timer.ElapsedMilliseconds < milliseconds);
    }

    static void Require(bool condition, string diagnostic = "assertion_failed")
    { if (!condition) throw new NativeAssertionFailure(diagnostic); }

    static void Focus(Form window, Control control)
    {
        window.Activate(); control.Focus(); Pump(80);
        Require(GetForegroundWindow() == window.Handle && control.Focused, "target_focus_lost");
    }

    static void InjectKeys(Form window, params ushort[] keys)
    {
        Require(GetForegroundWindow() == window.Handle, "foreground_before_keys");
        List<Input> events = new List<Input>();
        foreach (ushort key in keys)
            events.Add(new Input { Type = 1, Value = new InputUnion {
                Keyboard = new KeyboardInput { Key = key, Extra = TestMarker } } });
        for (int i = keys.Length - 1; i >= 0; i--)
            events.Add(new Input { Type = 1, Value = new InputUnion {
                Keyboard = new KeyboardInput { Key = keys[i], Flags = 2, Extra = TestMarker } } });
        Require(SendInput((uint)events.Count, events.ToArray(), Marshal.SizeOf(typeof(Input))) == events.Count);
        Pump(100);
    }

    static PointNative InjectClick(Form window, Control control)
    {
        Require(GetForegroundWindow() == window.Handle, "foreground_before_click");
        Rectangle bounds = control.RectangleToScreen(control.ClientRectangle);
        int x = bounds.X + bounds.Width / 2, y = bounds.Y + bounds.Height / 2;
        int left = GetSystemMetrics(76), top = GetSystemMetrics(77);
        int width = GetSystemMetrics(78), height = GetSystemMetrics(79);
        Input move = new Input { Type = 0, Value = new InputUnion {
            Mouse = new MouseInput { X = (x - left) * 65535 / (width - 1),
                Y = (y - top) * 65535 / (height - 1), Flags = 0xC001, Extra = TestMarker } } };
        Input down = new Input { Type = 0, Value = new InputUnion {
            Mouse = new MouseInput { Flags = 2, Extra = TestMarker } } };
        Input up = new Input { Type = 0, Value = new InputUnion {
            Mouse = new MouseInput { Flags = 4, Extra = TestMarker } } };
        Require(SendInput(3, new Input[] { move, down, up }, Marshal.SizeOf(typeof(Input))) == 3,
            "click_injection_failed");
        Pump(100);
        // Remember our intended position, not a user's subsequent cursor movement.
        return new PointNative { X = x, Y = y };
    }

    public static Dictionary<string, object> Run()
    {
        Dictionary<string, object> result = new Dictionary<string, object>();
        result["codex_submitted"] = false;
        result["codex_live_gate_verified"] = false;
        result["all_submission_paths_held"] = false;
        IntPtr previousWindow = GetForegroundWindow();
        PointNative previousCursor, lastCursor;
        GetCursorPos(out previousCursor); lastCursor = previousCursor;
        Form window = null;
        Gate gate = null;
        string stage = "initialization";
        try
        {
            Require((GetAsyncKeyState(0x10) & 0x8000) == 0 &&
                    (GetAsyncKeyState(0x11) & 0x8000) == 0 &&
                    (GetAsyncKeyState(0x12) & 0x8000) == 0);
            SetProcessDPIAware();
            window = new Form { Text = "Word Refiner submission-hold experiment", Width = 500, Height = 260,
                StartPosition = FormStartPosition.CenterScreen };
            TextBox input = new TextBox { Text = "Synthetic draft", Multiline = true, AcceptsReturn = true,
                Left = 20, Top = 20, Width = 430, Height = 65 };
            TextBox unrelatedInput = new TextBox { Left = 20, Top = 150, Width = 200 };
            Button send = new Button { Text = "Send to local test receiver", Left = 20, Top = 100, Width = 220 };
            Button other = new Button { Text = "Unrelated action", Left = 280, Top = 100, Width = 150 };
            window.Controls.AddRange(new Control[] { input, send, other, unrelatedInput });
            int received = 0, shiftEnter = 0, controlEnter = 0, otherClicks = 0, otherEnters = 0;
            send.Click += delegate { received++; };
            other.Click += delegate { otherClicks++; };
            unrelatedInput.KeyDown += delegate(object sender, KeyEventArgs e) { if (e.KeyCode == Keys.Enter) otherEnters++; };
            input.KeyDown += delegate(object sender, KeyEventArgs e) {
                if (e.KeyCode != Keys.Enter) return;
                if (e.Shift) { shiftEnter++; return; }
                if (e.Control) { controlEnter++; return; }
                if (!e.Alt) { received++; e.Handled = true; e.SuppressKeyPress = true; }
            };
            window.Show(); Pump(100);
            gate = new Gate(window, input, send);
            stage = "receiver_baseline";
            Focus(window, input); InjectKeys(window, 13); Require(received == 1);
            result[stage] = true;

            gate.Enabled = true;
            stage = "enter_hold";
            InjectKeys(window, 13); InjectKeys(window, 13);
            Require(received == 1 && gate.KeyboardBlocked == 2); result[stage] = true;
            stage = "newline_and_modifier_passthrough";
            InjectKeys(window, 0x10, 13); InjectKeys(window, 0x11, 13);
            Require(shiftEnter == 1 && controlEnter == 1 && received == 1); result[stage] = true;
            stage = "unrelated_input_passthrough";
            Focus(window, unrelatedInput); InjectKeys(window, 13);
            Require(otherEnters == 1 && received == 1); result[stage] = true;
            stage = "send_click_hold";
            lastCursor = InjectClick(window, send);
            Require(received == 1 && gate.MouseBlocked == 1, "mouse_hold_count_mismatch"); result[stage] = true;
            stage = "unrelated_click_passthrough";
            lastCursor = InjectClick(window, other);
            Require(otherClicks == 1 && received == 1); result[stage] = true;
            stage = "send_button_space_hold";
            Focus(window, send); InjectKeys(window, 32);
            Require(received == 1 && gate.KeyboardBlocked == 3); result[stage] = true;

            stage = "accessibility_invoke";
            IntPtr sendHandle = send.Handle;
            Task invocation = Task.Factory.StartNew(delegate {
                AutomationElement element = AutomationElement.FromHandle(sendHandle);
                ((InvokePattern)element.GetCurrentPattern(InvokePattern.Pattern)).Invoke();
            });
            Stopwatch deadline = Stopwatch.StartNew();
            while (!invocation.IsCompleted && deadline.ElapsedMilliseconds < 3000) Pump(20);
            Require(invocation.IsCompleted && !invocation.IsFaulted);
            Pump(100); Require(received == 2);
            result["accessibility_invoke_bypasses_input_hooks"] = true;

            stage = "explicit_release";
            gate.Enabled = false; lastCursor = InjectClick(window, send);
            Require(received == 3); result[stage] = true;
            result["keyboard_events_held"] = gate.KeyboardBlocked;
            result["mouse_presses_held"] = gate.MouseBlocked;
            result["receiver_events"] = received;
            result["status"] = "passed";
        }
        catch (Exception error)
        {
            result["status"] = "stopped"; result["stopped_at"] = stage;
            result["error_type"] = error.GetType().Name;
            // Only our allowlisted assertion codes may appear in output.
            NativeAssertionFailure assertion = error as NativeAssertionFailure;
            if (assertion != null) result["assertion"] = assertion.Diagnostic;
            result["test_window_foreground"] = window != null && GetForegroundWindow() == window.Handle;
            if (gate != null) {
                result["keyboard_events_held"] = gate.KeyboardBlocked;
                result["mouse_presses_held"] = gate.MouseBlocked;
                if (stage == "send_click_hold") {
                    result["tagged_click_point"] = new int[] { gate.TaggedClickPoint.X, gate.TaggedClickPoint.Y };
                    result["tagged_send_bounds"] = new int[] { gate.TaggedClickBounds.X,
                        gate.TaggedClickBounds.Y, gate.TaggedClickBounds.Width, gate.TaggedClickBounds.Height };
                    result["intended_click_point"] = new int[] { lastCursor.X, lastCursor.Y };
                }
            }
        }
        finally
        {
            if (gate != null) gate.Dispose();
            bool restoreFocus = window != null && GetForegroundWindow() == window.Handle;
            if (window != null) { window.Close(); window.Dispose(); }
            if (restoreFocus && previousWindow != IntPtr.Zero) SetForegroundWindow(previousWindow);
            PointNative currentCursor; GetCursorPos(out currentCursor);
            if (Math.Abs(currentCursor.X - lastCursor.X) <= 2 && Math.Abs(currentCursor.Y - lastCursor.Y) <= 2)
                SetCursorPos(previousCursor.X, previousCursor.Y);
        }
        return result;
    }
}
