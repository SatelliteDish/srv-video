// Choosing files from the device. Picked names are only ever shown or sent as a label.
import * as DocumentPicker from 'expo-document-picker';
import * as ImagePicker from 'expo-image-picker';
import { File } from 'expo-file-system';
import { Platform } from 'react-native';

import type { PickedFile } from './upload';

const VIDEO_EXTENSIONS: Record<string, string> = { mp4: 'video/mp4', m4v: 'video/mp4', mov: 'video/quicktime', webm: 'video/webm', mkv: 'video/x-matroska' };

const extensionOf = (name: string) => name.split('.').pop()?.toLowerCase() ?? '';

export const isVideoName = (name: string): boolean => extensionOf(name) in VIDEO_EXTENSIONS;

/** A file's name without its extension, to start the title off. */
export const titleFromName = (name: string): string => name.replace(/\.[^.]+$/, '').replace(/[_]+/g, ' ').trim();

/** From the phone's gallery. Asks for the original, so nothing's re-encoded before uploading. */
export async function pickVideoFromGallery(): Promise<PickedFile | null> {
  const result = await ImagePicker.launchImageLibraryAsync({
    mediaTypes: ['videos'],
    allowsEditing: false,
    videoExportPreset: ImagePicker.VideoExportPreset.Passthrough,
    preferredAssetRepresentationMode: ImagePicker.UIImagePickerPreferredAssetRepresentationMode.Current,
  });
  if (result.canceled) return null;
  const a = result.assets[0];
  const name = a.fileName ?? 'video.mp4';
  return { uri: a.uri, name, mime: a.mimeType ?? VIDEO_EXTENSIONS[extensionOf(name)] ?? 'video/mp4', size: a.fileSize ?? 0 };
}

/** From Files. Android reads large files in place; iOS can only do so through a copy. */
export async function pickVideoFromFiles(): Promise<PickedFile | null> {
  const result = await DocumentPicker.getDocumentAsync({ type: ['video/*', 'application/octet-stream'], copyToCacheDirectory: Platform.OS === 'ios' });
  if (result.canceled) return null;
  const a = result.assets[0];
  return { uri: a.uri, name: a.name, mime: VIDEO_EXTENSIONS[extensionOf(a.name)] ?? a.mimeType ?? 'video/mp4', size: a.size ?? 0 };
}

export async function pickImage(): Promise<PickedFile | null> {
  const result = await ImagePicker.launchImageLibraryAsync({ mediaTypes: ['images'], allowsEditing: false, quality: 1 });
  if (result.canceled) return null;
  const a = result.assets[0];
  return { uri: a.uri, name: a.fileName ?? 'image', mime: a.mimeType ?? 'image/jpeg', size: a.fileSize ?? 0 };
}

/**
 * Reads a small text file the person picks, or returns null if they cancel. Android reads it in
 * place: Expo Go can't read the picker's cached copy, and this leaves no copy of a private key
 * behind. iOS has to go through a copy. Only that copy is ever deleted, never the original.
 */
export async function pickTextFile(types: string[], maxBytes: number, tooBig: string): Promise<{ name: string; text: string } | null> {
  const copied = Platform.OS === 'ios';
  const picked = await DocumentPicker.getDocumentAsync({ type: types, copyToCacheDirectory: copied });
  if (picked.canceled) return null;
  const asset = picked.assets[0];
  const file = new File(asset.uri);
  try {
    if ((asset.size ?? 0) > maxBytes) throw new Error(tooBig);
    return { name: asset.name, text: await file.text() };
  } finally {
    if (copied && file.exists) file.delete();
  }
}
