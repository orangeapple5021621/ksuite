//! The names of Windows that the programs of the suite use, for systems without it: keys, places, messages and
//! texts, but none of its functions.

#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

pub mod core;

pub mod Win32 {
    pub mod Foundation;
    pub mod Storage {
        pub mod FileSystem;
    }
    pub mod System {
        pub mod Com {
            pub const COINIT_MULTITHREADED: u32 = 0;
            pub const COINIT_APARTMENTTHREADED: u32 = 2;
            pub const COINIT_DISABLE_OLE1DDE: u32 = 4;

            /// Threads need nothing to be prepared here.
            ///
            /// # Safety
            /// Always.
            pub unsafe fn CoInitializeEx(_: Option<*const std::ffi::c_void>, _: u32) -> crate::core::Result<()> {
                Ok(())
            }
        }
        pub mod Ole {
            /// Dragging and dropping needs nothing to be prepared here.
            ///
            /// # Safety
            /// Always.
            pub unsafe fn OleInitialize(_: Option<*const std::ffi::c_void>) -> crate::core::Result<()> {
                Ok(())
            }
        }
    }
    pub mod UI {
        pub mod Shell {
            use crate::core::GUID;

            pub const FOLDERID_Desktop: GUID = GUID::from_u128(0xB4BFCC3A_DB2C_424C_B029_7FE99A87C641);
            pub const FOLDERID_Documents: GUID = GUID::from_u128(0xFDD39AD0_238F_46AF_ADB4_6C85480369C7);
            pub const FOLDERID_Downloads: GUID = GUID::from_u128(0x374DE290_123F_4565_9164_39C4925E467B);
            pub const FOLDERID_Music: GUID = GUID::from_u128(0x4BD8D571_6D19_48D3_BE97_422220080E43);
            pub const FOLDERID_Pictures: GUID = GUID::from_u128(0x33E28130_4E1E_4676_835A_98395C3BC3BB);
            pub const FOLDERID_Videos: GUID = GUID::from_u128(0x18989B1D_99B5_455B_841C_AB7C74E4DDFC);
            pub const FOLDERID_Screenshots: GUID = GUID::from_u128(0xB7BEDE81_DF94_4682_A7D8_57A52620B86F);
            pub const FOLDERID_CameraRoll: GUID = GUID::from_u128(0xAB5FB87B_7CE2_4F83_915D_550846C9537B);
            pub const FOLDERID_Profile: GUID = GUID::from_u128(0x5E6C858F_0E22_4760_9AFE_EA3317B67173);

            /// Every window takes files here.
            ///
            /// # Safety
            /// Always.
            pub unsafe fn DragAcceptFiles(_: crate::Win32::Foundation::HWND, _: bool) {}
        }
        pub mod WindowsAndMessaging;
        pub mod Input {
            pub mod KeyboardAndMouse;
        }
    }
}
