/// What is playing, with its three buttons.
library;

import 'package:material_ui/material_ui.dart';

import '../contract/command.dart';
import '../contract/state.dart';
import 'controls.dart';
import 'theme.dart';

class MediaRow extends StatelessWidget {
  const MediaRow(this.media, {required this.onAction, super.key});

  final Media media;
  final ValueChanged<MediaAction> onAction;

  @override
  Widget build(BuildContext context) => Row(
    spacing: 4,
    children: [
      Expanded(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              media.title.isEmpty ? media.app : media.title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: AppText.medium,
            ),
            if (media.artist.isNotEmpty)
              Text(media.artist, maxLines: 1, overflow: TextOverflow.ellipsis, style: AppText.caption),
          ],
        ),
      ),
      RoundButton(icon: 'skip-back-fill', label: 'Предыдущий трек', onPressed: () => onAction(MediaAction.previous)),
      RoundButton(
        icon: media.playing ? 'pause-fill' : 'play-fill',
        label: media.playing ? 'Пауза' : 'Играть',
        filled: true,
        onPressed: () => onAction(MediaAction.playPause),
      ),
      RoundButton(icon: 'skip-forward-fill', label: 'Следующий трек', onPressed: () => onAction(MediaAction.next)),
    ],
  );
}
