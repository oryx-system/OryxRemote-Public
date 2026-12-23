import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/desktop/pages/install_page.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';

class _Binding extends Fake implements RustdeskImpl {
  String? options;

  @override
  Future<void> installInstallMe(
      {required String options, required String path, dynamic hint}) async {
    this.options = options;
  }

  @override
  dynamic noSuchMethod(Invocation invocation) {
    switch (invocation.memberName) {
      case #translate:
        return invocation.namedArguments[#name];
      case #installInstallPath:
        return r'C:\oryx-install-page-test-missing';
      case #installInstallOptions:
        return '{}';
      case #installShowRunWithoutInstall:
      case #isIncomingOnly:
      case #isOutgoingOnly:
      case #mainIsInstalled:
        return false;
    }
    final name = invocation.memberName.toString();
    if (name.contains('Option') || name.contains('Get')) return '';
    return super.noSuchMethod(invocation);
  }
}

void main() {
  testWidgets('update and firewall changes are only made when ticked',
      (tester) async {
    tester.view.physicalSize = const Size(1000, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('window_manager'), (_) async => false);

    Future<String?> installAfterTapping(List<String> labels) async {
      final binding = _Binding();
      platformFFI.setBindingForTesting(binding);
      await tester.pumpWidget(MaterialApp(
          theme: MyTheme.lightTheme, home: InstallPage(key: UniqueKey())));
      await tester.pump(const Duration(seconds: 1));
      for (final label in labels) {
        await tester.tap(find.text(label));
        await tester.pump();
      }
      await tester.runAsync(() async {
        await tester.tap(find.text('Accept and Install'));
        await Future.delayed(const Duration(milliseconds: 300));
      });
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
      return binding.options;
    }

    expect(await installAfterTapping([]), ' startmenu desktopicon');
    expect(
        await installAfterTapping(
            ['oryx-block-windows-update', 'oryx-firewall-off-install']),
        ' startmenu desktopicon oryx-block-wu oryx-fw-off');
  });
}
