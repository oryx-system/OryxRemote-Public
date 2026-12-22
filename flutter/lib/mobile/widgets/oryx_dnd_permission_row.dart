import 'package:flutter/material.dart';

import '../../common.dart';

const _kAccessNotificationPolicy =
    "android.permission.ACCESS_NOTIFICATION_POLICY";

/// Oryx: 방해 금지 모드에서도 접속 승인 요청이 울리게 하는 권한.
/// 승인 알림 채널은 이 권한이 있을 때만 방해 금지를 무시할 수 있다(OryxApprovalAlert.kt).
class OryxDndPermissionRow extends StatefulWidget {
  const OryxDndPermissionRow({Key? key}) : super(key: key);

  @override
  State<OryxDndPermissionRow> createState() => _OryxDndPermissionRowState();
}

class _OryxDndPermissionRowState extends State<OryxDndPermissionRow>
    with WidgetsBindingObserver {
  bool _granted = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _refresh();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) _refresh();
  }

  Future<void> _refresh() async {
    final granted =
        await AndroidPermissionManager.check(_kAccessNotificationPolicy);
    if (mounted && granted != _granted) setState(() => _granted = granted);
  }

  @override
  Widget build(BuildContext context) {
    return SwitchListTile(
        visualDensity: VisualDensity.compact,
        contentPadding: EdgeInsets.all(0),
        title: Text(translate("oryx-approval-dnd")),
        value: _granted,
        onChanged: _granted
            ? null
            : (_) async {
                await AndroidPermissionManager.request(
                    _kAccessNotificationPolicy);
                _refresh();
              });
  }
}
