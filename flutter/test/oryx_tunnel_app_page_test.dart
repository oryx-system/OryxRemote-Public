import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/mobile/pages/oryx_tunnel_app_page.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';

class _Binding extends Fake implements RustdeskImpl {
  @override
  dynamic noSuchMethod(Invocation invocation) {
    if (invocation.memberName == #translate) {
      return invocation.namedArguments[#name];
    }
    final name = invocation.memberName.toString();
    if (name.contains('Option') || name.contains('Get')) return '';
    return super.noSuchMethod(invocation);
  }
}

void main() {
  late Map<String, dynamic> answers;
  final calls = <MethodCall>[];

  setUp(() {
    TestWidgetsFlutterBinding.ensureInitialized();
    platformFFI.setBindingForTesting(_Binding());
    calls.clear();
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(const MethodChannel('mChannel'), (c) async {
      calls.add(c);
      return answers[c.method];
    });
  });

  testWidgets('shows a site network that still needs a static address',
      (tester) async {
    answers = {
      'oryx_tunnel_networks':
          '{"sites":[{"kind":"wifi","address":"192.168.1.50/24"},'
              '{"kind":"ethernet","address":""}],"internet":"cellular"}'
    };
    await tester.pumpWidget(MaterialApp(
        theme: MyTheme.lightTheme,
        home: const Scaffold(body: OryxTunnelNetworkCard())));
    await tester.pump();

    expect(find.text('192.168.1.50/24'), findsOneWidget);
    expect(find.text('oryx-tn-no-address'), findsOneWidget);
    expect(find.text('oryx-tn-cellular'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('a plugged-in USB LAN only needs one tap to allow it',
      (tester) async {
    answers = {
      'oryx_tunnel_networks': '{"sites":[],"internet":"cellular",'
          '"usb":{"state":"permission","detail":""}}'
    };
    await tester.pumpWidget(MaterialApp(
        theme: MyTheme.lightTheme,
        home: const Scaffold(body: OryxTunnelNetworkCard())));
    await tester.pump();

    expect(find.text('oryx-tn-no-site'), findsNothing);
    await tester.tap(find.text('oryx-tn-usb-allow'));
    expect(calls.last.method, 'oryx_tunnel_usb');
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('equipment check reports the result of the entered address',
      (tester) async {
    answers = {'oryx_tunnel_test': 'refused'};
    await tester.pumpWidget(MaterialApp(
        theme: MyTheme.lightTheme,
        home: const Scaffold(body: OryxTunnelTestCard())));
    await tester.enterText(find.byType(TextField).first, '192.168.1.210');
    await tester.enterText(find.byType(TextField).last, '2004');
    await tester.tap(find.text('oryx-tn-check'));
    await tester.pump();
    await tester.pump();

    expect(calls.single.arguments, {'host': '192.168.1.210', 'port': 2004});
    expect(find.text('oryx-tn-test-refused'), findsOneWidget);
  });
}
