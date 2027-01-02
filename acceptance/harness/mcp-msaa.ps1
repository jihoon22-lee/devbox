# Load only from the reviewed in-memory script. UIA identifies the control.
# WebView2 exposes the corresponding native accessibility action through MSAA.
function Initialize-McpMsaa {
  Add-Type -AssemblyName Accessibility
  Add-Type -AssemblyName WindowsBase
  $references=@([Accessibility.IAccessible].Assembly.Location,
                [System.Windows.Automation.AutomationElement].Assembly.Location,
                [System.Windows.Automation.ControlType].Assembly.Location,
                [System.Windows.Rect].Assembly.Location,
                [System.Diagnostics.Stopwatch].Assembly.Location)
  Add-Type -ErrorAction Stop -ReferencedAssemblies $references -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows;
using System.Windows.Automation;
using Accessibility;

public sealed class S7McpRefused : Exception {
  internal S7McpRefused(string code) : base(code) {}
}

public sealed class S7McpTarget {
  delegate bool Visit(IntPtr window, IntPtr context);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr root, Visit handler, IntPtr context);
  [DllImport("user32.dll")] static extern bool IsChild(IntPtr root,IntPtr node);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr window,StringBuilder name,int count);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("oleacc.dll")] static extern int AccessibleObjectFromWindow(IntPtr hwnd,uint id,ref Guid iid,[MarshalAs(UnmanagedType.Interface)]out Accessibility.IAccessible client);
  [DllImport("oleacc.dll")] static extern int WindowFromAccessibleObject([MarshalAs(UnmanagedType.Interface)] Accessibility.IAccessible obj,out IntPtr handle);
  [DllImport("oleacc.dll")] static extern int AccessibleChildren([MarshalAs(UnmanagedType.Interface)] Accessibility.IAccessible parent,int start,int count,[Out,MarshalAs(UnmanagedType.LPArray,SizeParamIndex=2)] object[] children,out int actual);

  // IUIAutomation::ElementFromIAccessible is slot 53 after IUnknown.
  // Compare two conversions, never the ID of the separate native UIA provider.
  [ComImport,Guid("30cbe57d-d9d0-452a-ab13-7ac5ac4825ee"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface Bridge {
    void Skip0(); void Skip1(); void Skip2(); void Skip3(); void Skip4(); void Skip5(); void Skip6(); void Skip7();
    void Skip8(); void Skip9(); void Skip10(); void Skip11(); void Skip12(); void Skip13(); void Skip14(); void Skip15();
    void Skip16(); void Skip17(); void Skip18(); void Skip19(); void Skip20(); void Skip21(); void Skip22(); void Skip23();
    void Skip24(); void Skip25(); void Skip26(); void Skip27(); void Skip28(); void Skip29(); void Skip30(); void Skip31();
    void Skip32(); void Skip33(); void Skip34(); void Skip35(); void Skip36(); void Skip37(); void Skip38(); void Skip39();
    void Skip40(); void Skip41(); void Skip42(); void Skip43(); void Skip44(); void Skip45(); void Skip46(); void Skip47();
    void Skip48(); void Skip49(); void Skip50(); void Skip51(); void Skip52();
    [PreserveSig] int ElementFromIAccessible([MarshalAs(UnmanagedType.Interface)] IAccessible node, int child,
      [MarshalAs(UnmanagedType.Interface)] out Proxy element);
  }
  [ComImport,Guid("d22108aa-8ac5-49a5-837b-37bbb3d7591e"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
  interface Proxy {
    void Skip();
    [PreserveSig] int GetRuntimeId([MarshalAs(UnmanagedType.SafeArray, SafeArraySubType=VarEnum.VT_I4)] out int[] id);
  }
  static int[] ProxyId(IAccessible node) {
    var bridge=(Bridge)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("ff48dba4-60ef-4201-aa87-54103eef594e")));
    Proxy proxy;
    int[] id;
    if (bridge.ElementFromIAccessible(node,0,out proxy)!=0 || proxy==null ||
        proxy.GetRuntimeId(out id)!=0 || id==null || id.Length<3 || id.Length>128)
      throw new S7McpRefused("unexpected");
    return id;
  }
  static void SameId(int[] first, int[] second) {
    if (first.Length!=second.Length) throw new S7McpRefused("unexpected");
    for (int i=0;i<first.Length;i++)
      if (first[i]!=second[i]) throw new S7McpRefused("unexpected");
  }

  const int Document=15, ListItem=34, PageTab=37, Text=42, PushButton=43, RadioButton=45, ComboBox=46;
  const int Unavailable=1, ReadOnly=64, Invisible=0x8000, Offscreen=0x10000, Protected=0x20000000;
  // Pin the action state. Focus and hover can change as the UI is read.
  const int Selected=2, Pressed=8, Checked=16, Mixed=32, Expanded=512, Collapsed=1024, Busy=2048;
  const int ActionMask=Selected|Pressed|Checked|Mixed|Expanded|Collapsed|Busy;
  readonly AutomationElement control, root;
  readonly string name, under;
  readonly bool app;
  readonly int role;
  readonly uint pid;
  readonly IntPtr window, frame;
  readonly uint framePid;
  readonly long main, epoch;
  readonly Stopwatch clock;
  readonly long started;
  readonly Func<long> idle;
  readonly Func<uint,long> mainHandle;
  readonly Func<uint,long,bool,long> appHandle;
  readonly BridgeMatch original;
  BridgeMatch verified;
  int consumed;

  sealed class BridgeMatch {
    public IAccessible Node;
    public int Visited, Documents, ActionState;
    public int[] Id;
    public AutomationElement DocumentRoot;
    public Rect Bounds;
  }

  static int Role(string kind, ControlType type) {
    if (kind=="Button" && type==ControlType.Button) return PushButton;
    if (kind=="Edit" && type==ControlType.Edit) return Text;
    if (kind=="Radio" && type==ControlType.RadioButton) return RadioButton;
    if (kind=="Option" && type==ControlType.ListItem) return ListItem;
    if (kind=="Tab" && type==ControlType.TabItem) return PageTab;
    if (kind=="Combo" && type==ControlType.ComboBox) return ComboBox;
    throw new S7McpRefused("unexpected");
  }

  public S7McpTarget(AutomationElement node, string kind, string label, string ancestor,
                     int process, long host, long view, Stopwatch budget, long baseline, Type reader) {
    if (process<=0 || host<=0 || view<0 || baseline<0 || !budget.IsRunning || String.IsNullOrEmpty(label))
      throw new S7McpRefused("window");
    // Reuse the owner helper's exact input and top-level HWND checks.
    idle=(Func<long>)Delegate.CreateDelegate(typeof(Func<long>),reader.GetMethod("IdleTick"));
    mainHandle=(Func<uint,long>)Delegate.CreateDelegate(typeof(Func<uint,long>),reader.GetMethod("MainHandle"));
    appHandle=(Func<uint,long,bool,long>)Delegate.CreateDelegate(typeof(Func<uint,long,bool,long>),reader.GetMethod("AppHandle"));
    clock=budget;
    started=clock.ElapsedMilliseconds;
    epoch=baseline;
    pid=(uint)process;
    main=host;
    app=view!=0;
    window=new IntPtr(app ? view : host);
    control=node;
    name=label;
    under=ancestor;
    role=Role(kind,control.Current.ControlType);
    CheckWindow();
    root=AutomationElement.FromHandle(window);
    frame=RenderHost();
    framePid=FrameProcess();
    original=Find();
  }

  void CheckInput() {
    if (!clock.IsRunning || clock.ElapsedMilliseconds-started>12000 || clock.ElapsedMilliseconds>230000)
      throw new S7McpRefused("timeout");
    if (idle()!=epoch) throw new S7McpRefused("desktop-input");
  }
  void CheckWindow() {
    CheckInput();
    if (mainHandle(pid)!=main || (app && appHandle(pid,main,false)!=window.ToInt64()))
      throw new S7McpRefused("window");
    CheckInput();
  }
  IntPtr RenderHost() {
    IntPtr found=IntPtr.Zero;
    int count=0;
    bool valid=true;
    EnumChildWindows(window,delegate(IntPtr child,IntPtr unused) {
      if (++count>256 || !IsChild(window,child)) return valid=false;
      var text=new StringBuilder(128);
      if (GetClassName(child,text,text.Capacity)<=0) return valid=false;
      if (text.ToString()=="Chrome_RenderWidgetHostHWND") {
        if (found!=IntPtr.Zero) return valid=false;
        found=child;
      }
      return true;
    },IntPtr.Zero);
    if (!valid || found==IntPtr.Zero || !IsChild(window,found)) throw new S7McpRefused("window");
    return found;
  }
  uint FrameProcess() {
    uint process;
    if (!IsChild(window,frame) || !IsWindowVisible(frame) ||
        GetWindowThreadProcessId(frame,out process)==0 || process==0) throw new S7McpRefused("window");
    return process;
  }
  void CheckFrame() {
    CheckWindow();
    if (RenderHost()!=frame || FrameProcess()!=framePid || root.Current.ProcessId!=pid ||
        root.Current.NativeWindowHandle!=window.ToInt64() || !Automation.Compare(root,AutomationElement.FromHandle(window)))
      throw new S7McpRefused("window");
  }

  void Walk(IAccessible node, BridgeMatch match, int documents, bool context, int depth) {
    if (++match.Visited>2048 || depth>96) throw new S7McpRefused("ambiguous");
    CheckInput();
    int current=(int)node.get_accRole(0);
    if (current==Document) documents++;
    if (current==role && context && node.get_accName(0)==name) {
      if (match.Node!=null) throw new S7McpRefused("ambiguous");
      match.Node=node;
      match.Documents=documents;
      match.ActionState=(int)node.get_accState(0) & ActionMask;
    }
    if (!context && node.get_accName(0)==under) context=true;
    int n=node.accChildCount;
    if (n==0) return;
    if (n<0 || n>512 || match.Visited+n>2048) throw new S7McpRefused("ambiguous");
    var children=new object[n];
    int count;
    if (AccessibleChildren(node,0,n,children,out count)!=0 || count!=n) throw new S7McpRefused("unexpected");
    foreach (object item in children) {
      var child=item as IAccessible;
      if (child==null) throw new S7McpRefused("unexpected");
      Walk(child,match,documents,context,depth+1);
    }
  }

  AutomationElement DocumentOfControl(int expected) {
    if (expected<1 || expected>(app ? 3 : 1)) throw new S7McpRefused("window");
    AutomationElement parent=control, document=null;
    for (int i=0;i<96;i++) {
      parent=TreeWalker.RawViewWalker.GetParent(parent);
      if (parent==null) break;
      if (Automation.Compare(root,parent)) {
        if (expected==0 && document!=null) return document;
        break;
      }
      if (parent.Current.ControlType==ControlType.Document) {
        expected--;
        if (document==null) document=parent;
      }
    }
    throw new S7McpRefused("window");
  }

  BridgeMatch Find() {
    CheckFrame();
    var iid=typeof(IAccessible).GUID;
    IAccessible client;
    if (AccessibleObjectFromWindow(frame,unchecked((uint)-4),ref iid,out client)!=0 || client==null)
      throw new S7McpRefused("unavailable");
    var match=new BridgeMatch();
    Walk(client,match,0,String.IsNullOrEmpty(under),0);
    if (match.Node==null) throw new S7McpRefused("unexpected");
    match.DocumentRoot=DocumentOfControl(match.Documents);
    match.Bounds=control.Current.BoundingRectangle;
    match.Id=ProxyId(match.Node);
    Validate(match);
    return match;
  }

  void Validate(BridgeMatch match) {
    IAccessible node=match.Node;
    IntPtr handle;
    if (WindowFromAccessibleObject(node,out handle)!=0 || handle!=frame ||
        !Automation.Compare(match.DocumentRoot,DocumentOfControl(match.Documents)))
      throw new S7McpRefused("window");
    int state=(int)node.get_accState(0);
    if ((state & ActionMask)!=match.ActionState) throw new S7McpRefused("unexpected");
    if ((state & (Unavailable|Protected|Invisible|Offscreen))!=0 || !control.Current.IsEnabled ||
        control.Current.IsPassword || control.Current.IsOffscreen || control.Current.Name!=name ||
        (int)node.get_accRole(0)!=role || node.get_accName(0)!=name) throw new S7McpRefused("unexpected");
    if (role==Text) {
      object pattern;
      if ((state & ReadOnly)!=0 || !control.TryGetCurrentPattern(ValuePattern.Pattern,out pattern) ||
          ((ValuePattern)pattern).Current.IsReadOnly || ((ValuePattern)pattern).Current.Value!="" ||
          !String.IsNullOrEmpty(node.get_accValue(0))) throw new S7McpRefused("input");
    }
    // Geometry is compared only. No point is computed or used for dispatch.
    int x,y,w,h;
    node.accLocation(out x,out y,out w,out h,0);
    Rect rect=control.Current.BoundingRectangle;
    if (w<=0 || h<=0 || x!=rect.X || y!=rect.Y || w!=rect.Width || h!=rect.Height || rect!=match.Bounds)
      throw new S7McpRefused("unexpected");
    CheckFrame();
  }

  public void Recheck() {
    if (verified!=null || consumed!=0) throw new S7McpRefused("unexpected");
    var current=Find();
    SameId(original.Id,current.Id);
    if (current.ActionState!=original.ActionState || current.Bounds!=original.Bounds || current.Documents!=original.Documents ||
        !Automation.Compare(original.DocumentRoot,current.DocumentRoot)) throw new S7McpRefused("unexpected");
    verified=current;
  }

  public void Dispatch(string value) {
    // Once claimed, even an exception from the provider cannot authorize a retry.
    if (Interlocked.Exchange(ref consumed,1)!=0 || verified==null) throw new S7McpRefused("unexpected");
    if ((role==Text)!=!String.IsNullOrEmpty(value)) throw new S7McpRefused("input");
    SameId(verified.Id,ProxyId(verified.Node));
    Validate(verified);
    CheckInput();
    if (role==Text) verified.Node.set_accValue(0,value);
    else verified.Node.accDoDefaultAction(0);
  }
}
'@
}

function Stop-McpMsaa($Failure) {
  $cause=$Failure.Exception.GetBaseException()
  if ($cause -is [S7McpRefused] -and $cause.Message -cin 'window','input','desktop-input','unavailable','timeout','ambiguous') {
    throw $cause.Message
  }
  throw 'unexpected'
}
