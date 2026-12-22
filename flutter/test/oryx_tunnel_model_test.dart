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
}
