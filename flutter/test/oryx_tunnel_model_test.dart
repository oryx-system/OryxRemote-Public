import 'package:flutter_hbb/models/oryx_tunnel_model.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('an entry is busy only while a program is attached and data moves', () {
    final t0 = DateTime(2026);
    DateTime at(int s) => t0.add(Duration(seconds: s));
    final e = OryxTunnelEntry();

    e.update(0, 0, at(0));
    expect(e.busy(at(0)), false);
    e.update(1, 100, at(1));
    expect(e.busy(at(1)), true);
    e.update(1, 100, at(4));
    expect(e.busy(at(4)), false);
    e.update(1, 200, at(5));
    e.update(0, 200, at(5));
    expect(e.busy(at(5)), false);
  });

  test('a device can be added to an open tunnel unless its entry is taken', () {
    final rules = [
      [(2 << 16) | 2002, '192.168.1.210', 2002]
    ];
    final lan = {'192.168.1.210': '127.128.0.2:47110'};
    final plc2 = [(5 << 16) | 2002, '192.168.1.211', 2002];
    expect(oryxRulesToAdd(rules, lan, plc2, lanOn: false), [
      plc2,
      [(5 << 16) | 47110, 'LAN:192.168.1.211', 1],
    ]);
    expect(oryxRulesToAdd(rules, lan, plc2, lanOn: true), [plc2]);
    expect(
        oryxRulesToAdd(rules, lan, [(2 << 16) | 2002, '192.168.1.9', 2002],
            lanOn: false),
        []);
  });

  test('the virtual LAN uses one rule per device address', () {
    expect(
        oryxLanRules([
          [(2 << 16) | 2002, '192.168.1.210', 2002],
          [(3 << 16) | 3510, '192.168.1.212', 3510],
          [(3 << 16) | 5912, '192.168.1.212', 5912],
        ]),
        [
          [(2 << 16) | 47110, 'LAN:192.168.1.210', 1],
          [(3 << 16) | 47110, 'LAN:192.168.1.212', 1],
        ]);
  });
}
