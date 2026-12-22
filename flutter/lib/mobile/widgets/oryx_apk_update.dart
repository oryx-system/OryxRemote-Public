import 'dart:async';

import 'package:flutter/material.dart';

import '../../common.dart';

/// Oryx: NAS에 새 APK가 있으면 보이는 업데이트 버튼(지시서 4-13, OryxApkUpdate.kt).
/// 누르면 받아서 서명을 확인한 뒤 안드로이드 설치 화면을 띄운다.
class OryxApkUpdateButton extends StatefulWidget {
  const OryxApkUpdateButton({Key? key}) : super(key: key);

  @override
  State<OryxApkUpdateButton> createState() => _OryxApkUpdateButtonState();
}

class _OryxApkUpdateButtonState extends State<OryxApkUpdateButton> {
  String _version = '';
  bool _installing = false;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    Future.delayed(const Duration(seconds: 3), _check);
    _timer = Timer.periodic(const Duration(minutes: 30), (_) => _check());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _check() async {
    if (_installing) return;
    final v =
        await gFFI.invokeMethodWithResult<String>("oryx_apk_check") ?? '';
    if (mounted && v != _version) setState(() => _version = v);
  }

  Future<void> _install() async {
    setState(() => _installing = true);
    final err =
        await gFFI.invokeMethodWithResult<String>("oryx_apk_install") ?? '';
    if (!mounted) return;
    setState(() => _installing = false);
    if (err.isNotEmpty) {
      showToast('${translate('oryx-update-failed')}: $err');
    }
  }

  @override
  Widget build(BuildContext context) {
    if (_version.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
      child: SizedBox(
        width: double.infinity,
        child: ElevatedButton.icon(
          style: ElevatedButton.styleFrom(
            backgroundColor: MyTheme.accent,
            foregroundColor: Colors.white,
            disabledBackgroundColor: MyTheme.accent.withOpacity(0.6),
            disabledForegroundColor: Colors.white,
            padding: const EdgeInsets.symmetric(vertical: 10, horizontal: 10),
          ),
          onPressed: _installing ? null : _install,
          icon: _installing
              ? const SizedBox(
                  width: 16,
                  height: 16,
                  child: CircularProgressIndicator(
                      strokeWidth: 2, color: Colors.white))
              : const Icon(Icons.system_update_alt, size: 18),
          label: Text(_installing
              ? translate('oryx-updating')
              : translate('oryx-update-to').replaceAll('{}', _version)),
        ),
      ),
    );
  }
}
