import 'dart:ffi' hide Size;
import 'dart:ui' show Offset, Rect;

import 'package:ffi/ffi.dart';

import 'package:flutter_hbb/models/oryx_tab_drop.dart';
import 'package:win32/win32.dart' as win32;

/// Get windows target build number.
///
/// [Note]
/// Please use this function wrapped with `Platform.isWindows`.
int getWindowsTargetBuildNumber_() {
  final rtlGetVersion = DynamicLibrary.open('ntdll.dll').lookupFunction<
      Void Function(Pointer<win32.OSVERSIONINFOEX>),
      void Function(Pointer<win32.OSVERSIONINFOEX>)>('RtlGetVersion');
  final osVersionInfo = _getOSVERSIONINFOEXPointer();
  rtlGetVersion(osVersionInfo);
  int buildNumber = osVersionInfo.ref.dwBuildNumber;
  calloc.free(osVersionInfo);
  return buildNumber;
}

/// Get Windows OS version pointer
///
/// [Note]
/// Please use this function wrapped with `Platform.isWindows`.
Pointer<win32.OSVERSIONINFOEX> _getOSVERSIONINFOEXPointer() {
  final pointer = calloc<win32.OSVERSIONINFOEX>();
  pointer.ref
    ..dwOSVersionInfoSize = sizeOf<win32.OSVERSIONINFOEX>()
    ..dwBuildNumber = 0
    ..dwMajorVersion = 0
    ..dwMinorVersion = 0
    ..dwPlatformId = 0
    ..szCSDVersion = ''
    ..wServicePackMajor = 0
    ..wServicePackMinor = 0
    ..wSuiteMask = 0
    ..wProductType = 0
    ..wReserved = 0;
  return pointer;
}

Rect _rect(win32.RECT r) => Rect.fromLTRB(r.left.toDouble(), r.top.toDouble(),
    r.right.toDouble(), r.bottom.toDouble());

/// Oryx: 커서 아래에 있는 맨 위 창.
int oryxWindowAtCursor_() {
  final pt = calloc<win32.POINT>();
  try {
    win32.GetCursorPos(pt);
    return win32.GetAncestor(
        win32.WindowFromPoint(pt.ref), win32.GET_ANCESTOR_FLAGS.GA_ROOT);
  } finally {
    calloc.free(pt);
  }
}

/// Oryx: 탭을 놓은 자리. [below]면 [source] 창 바로 아래에 깔린 창을 찾는다(창째 끌었을 때).
OryxTabDrop? oryxTabDropAtCursor_(int source,
    {required bool below, required double tabBarHeight}) {
  final pt = calloc<win32.POINT>();
  final rc = calloc<win32.RECT>();
  final cloaked = calloc<Uint32>();
  final name = win32.wsalloc(64);
  final mi = calloc<win32.MONITORINFO>()
    ..ref.cbSize = sizeOf<win32.MONITORINFO>();
  try {
    if (win32.GetCursorPos(pt) == 0 || win32.GetWindowRect(source, rc) == 0) {
      return null;
    }
    final cursor = Offset(pt.ref.x.toDouble(), pt.ref.y.toDouble());
    final sourceRect = _rect(rc.ref);
    final monitor = win32.MonitorFromPoint(
        pt.ref, win32.MONITOR_FROM_FLAGS.MONITOR_DEFAULTTONEAREST);
    if (win32.GetMonitorInfo(monitor, mi) == 0) return null;

    // 화면 끝에 놓으면 윈도우의 창 맞춤 안내가 커서를 덮으므로, 끌던 창부터 아래로 찾는다.
    var hwnd = below ? source : oryxWindowAtCursor_();
    if (below) {
      do {
        hwnd = win32.GetWindow(hwnd, win32.GET_WINDOW_CMD.GW_HWNDNEXT);
        if (hwnd == 0) break;
        if (win32.IsWindowVisible(hwnd) == 0 || win32.IsIconic(hwnd) != 0) {
          continue;
        }
        // 다른 가상 데스크톱의 창과 잠든 스토어 앱은 '보이는 창'으로 나오지만 화면에는 없다.
        cloaked.value = 0;
        win32.DwmGetWindowAttribute(hwnd,
            win32.DWMWINDOWATTRIBUTE.DWMWA_CLOAKED, cloaked, sizeOf<Uint32>());
        final style = win32.GetWindowLongPtr(
            hwnd, win32.WINDOW_LONG_PTR_INDEX.GWL_EXSTYLE);
        // 화면 끝에 놓으면 윈도우의 창 배치 도우미가 끌던 창 바로 아래에 깔린다.
        win32.GetClassName(hwnd, name, 64);
        if (cloaked.value == 0 &&
            name.toDartString() != 'XamlExplorerHostIslandWindow' &&
            style & win32.WINDOW_EX_STYLE.WS_EX_TRANSPARENT == 0 &&
            win32.GetWindowRect(hwnd, rc) != 0 &&
            _rect(rc.ref).contains(cursor)) {
          break;
        }
      } while (true);
    }
    final window =
        hwnd != 0 && win32.GetWindowRect(hwnd, rc) != 0 ? _rect(rc.ref) : null;
    final scale = win32.GetDpiForWindow(hwnd == 0 ? source : hwnd) / 96;
    return OryxTabDrop(
      cursor: cursor,
      window: window,
      onTabBar: window != null &&
          cursor.dy - window.top < (tabBarHeight + 12) * scale,
      onSource: hwnd == source,
      source: sourceRect,
      sourceMaximized: win32.IsZoomed(source) != 0,
      work: _rect(mi.ref.rcWork),
      scale: scale,
    );
  } finally {
    calloc.free(pt);
    calloc.free(rc);
    calloc.free(cloaked);
    win32.free(name);
    calloc.free(mi);
  }
}
