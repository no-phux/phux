# Images and files

## Pasting

Pasting an image uploads it to the server and types its path at the prompt,
for agents that read images. Files pasted type as quoted paths.

## Attaching from a phone

On iOS the paperclip in the key bar (or ⇧⌘O on a hardware keyboard) opens
**Screenshots**, **Photo Library**, **Take Photo** and **Choose File**. Up to
ten picks upload to the pane's host and their paths are typed at the prompt,
in order; paste does the same with a copied image. The system pickers hand
over only what was picked, so nothing asks for the photo library.

HEIC and other images agents can't read become JPEG; everything else goes byte
for byte, up to 48 MB each. Picks go to the pane that had the keyboard when
the menu opened, and are refused aloud if that pane closed or the phone moved
to another computer. A photo keeps the location the picker says it includes.
