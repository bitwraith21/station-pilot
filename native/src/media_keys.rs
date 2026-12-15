use serde::Deserialize;
use windows::{
    core::{factory, Result, HSTRING},
    Foundation::TypedEventHandler,
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    },
    Win32::{Foundation::HWND, System::WinRT::ISystemMediaTransportControlsInterop},
};

#[derive(Deserialize, PartialEq, Clone)]
pub(crate) struct Playback {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

pub(crate) struct WindowsMedia {
    controls: SystemMediaTransportControls,
    handler_token: i64,
}

impl WindowsMedia {
    pub(crate) fn attach(
        tx: crossbeam_channel::Sender<crate::studio::Notice>,
        owner: HWND,
    ) -> Result<Self> {
        let interop =
            factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(owner)? };
        controls.SetIsEnabled(false)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;

        let pressed = TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let action = match args.Button()? {
                SystemMediaTransportControlsButton::Play => true,
                SystemMediaTransportControlsButton::Pause => false,
                _ => return Ok(()),
            };
            let _ = tx.send(crate::studio::Notice::Transport(action));
            Ok(())
        });
        let handler_token = controls.ButtonPressed(&pressed)?;
        Ok(Self {
            controls,
            handler_token,
        })
    }

    pub(crate) fn publish(&self, playback: Option<Playback>) -> Result<()> {
        let Some(playback) = playback else {
            self.controls
                .SetPlaybackStatus(MediaPlaybackStatus::Stopped)?;
            return self.controls.SetIsEnabled(false);
        };
        let display = self.controls.DisplayUpdater()?;
        display.SetType(MediaPlaybackType::Music)?;
        let music = display.MusicProperties()?;
        music.SetTitle(&HSTRING::from(playback.title))?;
        music.SetArtist(&HSTRING::from(playback.artist))?;
        display.Update()?;
        self.controls.SetPlaybackStatus(if playback.playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        })?;
        self.controls.SetIsEnabled(true)
    }
}

impl Drop for WindowsMedia {
    fn drop(&mut self) {
        let _ = self.controls.RemoveButtonPressed(self.handler_token);
        let _ = self.controls.SetIsEnabled(false);
    }
}
