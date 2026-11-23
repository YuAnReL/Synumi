using System;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

// Only the methods called by the probe have full COM signatures. The other
// entries reserve their slots in the native vtable and must not be called.
[ComImport, Guid("aa80e801-2021-11d2-93e0-0060b067b86e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IProbeThreadManager
{
    void Activate(out int clientId);
    void Deactivate();
    void CreateDocumentManager(out IProbeDocumentManager manager);
    void EnumDocumentManagers();
    void GetFocus(out IProbeDocumentManager manager);
    void SetFocus(IProbeDocumentManager manager);
}

[ComImport, Guid("aa80e7f4-2021-11d2-93e0-0060b067b86e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IProbeDocumentManager
{
    void CreateContext();
    void Push();
    void Pop();
    void GetTop(out IProbeContext context);
}

[ComImport, Guid("aa80e7fd-2021-11d2-93e0-0060b067b86e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IProbeContext
{
    [PreserveSig] int RequestEditSession(int clientId, [MarshalAs(UnmanagedType.Interface)] IProbeEditSession session, int flags, out int sessionResult);
    void InWriteSession();
    void GetSelection(int cookie, uint index, uint count, out ProbeSelection selection, out uint fetched);
}

[StructLayout(LayoutKind.Sequential)]
public struct ProbeSelection
{
    [MarshalAs(UnmanagedType.Interface)] public IProbeRange Range;
    public int ActiveEnd;
    public int InterimCharacter;
}

[ComVisible(true), Guid("aa80e803-2021-11d2-93e0-0060b067b86e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IProbeEditSession
{
    [PreserveSig] int DoEditSession(int cookie);
}

[ComVisible(true), ClassInterface(ClassInterfaceType.None)]
public sealed class ProbeEditSession : IProbeEditSession
{
    internal Action<int> Edit;
    internal Exception Error;

    public int DoEditSession(int cookie)
    {
        try { Edit(cookie); return 0; }
        catch (Exception error) { Error = error; return error.HResult; }
    }
}

[ComImport, Guid("aa80e7ff-2021-11d2-93e0-0060b067b86e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IProbeRange
{
    void GetText(int cookie, int flags, [Out, MarshalAs(UnmanagedType.LPArray, ArraySubType = UnmanagedType.U2, SizeParamIndex = 3)] char[] text, int capacity, out int length);
    void SetText(int cookie, int flags, [MarshalAs(UnmanagedType.LPWStr)] string text, int length);
    void GetFormattedText();
    void GetEmbedded();
    void InsertEmbedded();
    void ShiftStart();
    void ShiftEnd();
    void ShiftStartToRange();
    void ShiftEndToRange(int cookie, IProbeRange range, int anchor);
    void ShiftStartRegion();
    void ShiftEndRegion();
    void IsEmpty();
    void Collapse(int cookie, int anchor);
    void IsEqualStart();
    void IsEqualEnd();
    void CompareStart(int cookie, IProbeRange range, int anchor, out int comparison);
    void CompareEnd();
    void AdjustForInsert();
    void GetGravity();
    void SetGravity(int cookie, int startGravity, int endGravity);
    void Clone(out IProbeRange clone);
}

public sealed class TsfProbe
{
    private const int Start = 0;
    private const int End = 1;
    private const int Backward = 0;
    private const int SyncRead = 3;
    private const int SyncReadWrite = 7;
    private readonly IProbeContext context;
    private readonly int clientId;
    private IProbeRange checkpoint;

    [DllImport("msctf.dll", ExactSpelling = true, PreserveSig = false)]
    private static extern void TF_CreateThreadMgr(out IProbeThreadManager manager);

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr window, StringBuilder title, int capacity);

    public static bool EdgeFixtureIsFocused()
    {
        IntPtr window = GetForegroundWindow();
        if (window == IntPtr.Zero) { return false; }
        var caption = new StringBuilder(256);
        GetWindowText(window, caption, caption.Capacity);
        return caption.ToString().StartsWith("Synomi TSF test fixture (editor focused)", StringComparison.Ordinal);
    }

    public TsfProbe(object threadManager, object document, int client)
    {
        var manager = (IProbeThreadManager)threadManager;
        manager.SetFocus((IProbeDocumentManager)document);
        IProbeDocumentManager focused;
        manager.GetFocus(out focused);
        if (focused == null) { throw new InvalidOperationException("Fixture did not receive TSF focus"); }
        focused.GetTop(out context);
        clientId = client;
    }

    public static bool HasFocusedDocument()
    {
        IProbeThreadManager manager;
        TF_CreateThreadMgr(out manager);
        int client;
        manager.Activate(out client);
        try
        {
            IProbeDocumentManager document;
            manager.GetFocus(out document);
            return document != null;
        }
        finally { manager.Deactivate(); }
    }

    public static bool HasFocusedDocumentOnSeparateSta()
    {
        bool found = false;
        Exception failure = null;
        var thread = new Thread(() =>
        {
            try { found = HasFocusedDocument(); }
            catch (Exception error) { failure = error; }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();
        if (failure != null) { throw new InvalidOperationException("Separate STA probe", failure); }
        return found;
    }

    private void Edit(int flags, Action<int> callback)
    {
        var session = new ProbeEditSession { Edit = callback };
        int result;
        int request = context.RequestEditSession(clientId, session, flags, out result);
        if (request < 0)
        {
            string message = String.Format("RequestEditSession returned 0x{0:X8} / 0x{1:X8}", request, result);
            throw new COMException(message, request);
        }
        if (session.Error != null) { throw session.Error; }
        Marshal.ThrowExceptionForHR(result);
    }

    private IProbeRange GetSelection(int cookie)
    {
        ProbeSelection selection;
        uint count;
        context.GetSelection(cookie, uint.MaxValue, 1, out selection, out count);
        if (count != 1 || selection.Range == null || selection.InterimCharacter != 0)
        {
            throw new InvalidOperationException("Expected one committed selection");
        }
        return selection.Range;
    }

    private IProbeRange GetTarget(int cookie)
    {
        var selection = GetSelection(cookie);
        int selected;
        selection.CompareStart(cookie, selection, End, out selected);
        if (selected != 0 || checkpoint == null) { return selection; }

        int relative;
        checkpoint.CompareStart(cookie, selection, Start, out relative);
        if (relative > 0) { throw new InvalidOperationException("Caret precedes checkpoint"); }
        IProbeRange target;
        checkpoint.Clone(out target);
        target.ShiftEndToRange(cookie, selection, Start);
        return target;
    }

    private static string Read(int cookie, IProbeRange range)
    {
        var buffer = new char[1024];
        int length;
        range.GetText(cookie, 0, buffer, buffer.Length, out length);
        if (length >= buffer.Length) { throw new InvalidOperationException("Fixture exceeded limit"); }
        return new string(buffer, 0, length);
    }

    public string Capture()
    {
        string text = null;
        Edit(SyncRead, cookie => text = Read(cookie, GetTarget(cookie)));
        return text;
    }

    public bool Apply(string original, string replacement)
    {
        bool applied = false;
        Edit(SyncReadWrite, cookie =>
        {
            var target = GetTarget(cookie);
            if (!String.Equals(Read(cookie, target), original, StringComparison.Ordinal)) { return; }
            target.SetText(cookie, 0, replacement, replacement.Length);
            if (!String.Equals(Read(cookie, target), replacement, StringComparison.Ordinal))
            {
                throw new InvalidOperationException("Readback differs from the approved text");
            }
            target.Collapse(cookie, End);
            target.SetGravity(cookie, Backward, Backward);
            checkpoint = target;
            applied = true;
        });
        return applied;
    }
}
