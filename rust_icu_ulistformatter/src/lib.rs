// Copyright 2020 Google LLC
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//      http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! # ICU list formatting support for rust
//!
//! This crate provides locale-sensitive list formatting, based on the list
//! formatting as implemente by the ICU library.  Specifically, the functionality
//! exposed through its C API, as available in the [header `ulisetformatter.h`][header].
//!
//!   [header]: https://unicode-org.github.io/icu-docs/apidoc/released/icu4c/ulistformatter_8h.html
//!
//! > Are you missing some features from this crate?  Consider [reporting an
//! issue](https://github.com/google/rust_icu/issues) or even [contributing the
//! functionality](https://github.com/google/rust_icu/pulls).
//!
//! ## Examples
//!
//! > TBD

use {
    rust_icu_common as common, rust_icu_sys as sys,
    rust_icu_sys::versioned_function,
    rust_icu_ustring as ustring,
    std::{convert::TryFrom, ffi, ptr},
};

#[derive(Debug)]
pub struct UListFormatter {
    rep: ptr::NonNull<sys::UListFormatter>,
}

impl Drop for UListFormatter {
    /// Implements ulistfmt_close`.
    fn drop(&mut self) {
        unsafe { versioned_function!(ulistfmt_close)(self.rep.as_ptr()) };
    }
}

impl UListFormatter {
    /// Implements ulistfmt_open`.
    pub fn try_new(locale: &str) -> Result<UListFormatter, common::Error> {
        let locale_cstr = ffi::CString::new(locale)?;
        let mut status = common::Error::OK_CODE;
        // Unsafety note: this is the way to create the formatter.  We expect all
        // the passed-in values to be well-formed.
        let rep = unsafe {
            assert!(common::Error::is_ok(status));
            versioned_function!(ulistfmt_open)(locale_cstr.as_ptr(), &mut status)
                as *mut sys::UListFormatter
        };
        common::Error::ok_or_warning(status)?;
        Ok(UListFormatter {
            rep: ptr::NonNull::new(rep).unwrap(),
        })
    }

    /// Implements `ulistfmt_openForType`.  Since ICU 67.
    pub fn try_new_styled(
        locale: &str,
        format_type: sys::UListFormatterType,
        format_width: sys::UListFormatterWidth,
    ) -> Result<UListFormatter, common::Error> {
        let locale_cstr = ffi::CString::new(locale)?;
        let mut status = common::Error::OK_CODE;
        // Unsafety note: this is the way to create the formatter.  We expect all
        // the passed-in values to be well-formed.
        let rep = unsafe {
            assert!(common::Error::is_ok(status));
            versioned_function!(ulistfmt_openForType)(
                locale_cstr.as_ptr(),
                format_type,
                format_width,
                &mut status,
            ) as *mut sys::UListFormatter
        };
        common::Error::ok_or_warning(status)?;
        Ok(UListFormatter {
            rep: ptr::NonNull::new(rep).unwrap(),
        })
    }

    /// Implements `ulistfmt_format`.
    pub fn format(&self, list: &[&str]) -> Result<String, common::Error> {
        let result = self.format_uchar(list)?;
        String::try_from(&result)
    }

    /// Implements `ulistfmt_format`.
    // TODO: this method call is repetitive, and should probably be pulled out into a macro.
    // TODO: rename this function into format_uchar.
    pub fn format_uchar(&self, list: &[&str]) -> Result<ustring::UChar, common::Error> {
        let len_i32 = i32::try_from(list.len()).map_err(common::Error::wrapper)?;
        let list_ustr = UCharArray::try_from(list)?;
        const CAPACITY: usize = 200;
        let capacity_i32 = i32::try_from(CAPACITY).map_err(common::Error::wrapper)?;
        let (pointers, strlens, _len) = list_ustr.as_pascal_strings();

        // This is similar to buffered_string_method_with_retry, except the buffer
        // consists of [sys::UChar]s.
        let mut status = common::Error::OK_CODE;
        let mut buf: Vec<sys::UChar> = vec![0; CAPACITY];

        let full_len: i32 = unsafe {
            assert!(common::Error::is_ok(status));
            versioned_function!(ulistfmt_format)(
                self.rep.as_ptr(),
                pointers,
                strlens,
                len_i32,
                buf.as_mut_ptr(),
                capacity_i32,
                &mut status,
            )
        };
        if status == sys::UErrorCode::U_BUFFER_OVERFLOW_ERROR
            || (common::Error::is_ok(status) && full_len > capacity_i32)
        {
            status = common::Error::OK_CODE;
            assert!(full_len > 0);
            let full_len_usize = usize::try_from(full_len).map_err(common::Error::wrapper)?;
            buf.resize(full_len_usize, 0);
            unsafe {
                assert!(common::Error::is_ok(status), "status: {:?}", status);
                versioned_function!(ulistfmt_format)(
                    self.rep.as_ptr(),
                    pointers,
                    strlens,
                    len_i32,
                    buf.as_mut_ptr(),
                    full_len,
                    &mut status,
                )
            };
        }
        common::Error::ok_or_warning(status)?;
        if full_len >= 0 {
            let full_len_usize = usize::try_from(full_len).map_err(common::Error::wrapper)?;
            buf.resize(full_len_usize, 0);
        }
        Ok(ustring::UChar::from(buf))
    }
}

/// A helper array that deconstructs [ustring::UChar] into constituent raw parts
/// that can be passed into formatting functions that use array APIs for parameter-passing.
///
/// Create with [UCharArray::try_from], and then use [UCharArray::as_pascal_strings] to get
/// the respective sizes.
#[derive(Debug)]
struct UCharArray {
    // The elements of the array.
    elements: Vec<ustring::UChar>,
    // Pointers to the respective elements.
    pointers: Vec<*const sys::UChar>,
    // The string lengths (in ustring::UChar units) of respective elements.
    // These strlens are what `listfmt_format` expects, so can't be `usize` but
    // *must* be `i32`.
    strlens: Vec<i32>,
}

impl<T> TryFrom<&[T]> for UCharArray
where
    T: AsRef<str>,
{
    type Error = common::Error;

    /// Creates a new [UCharArray] from an array of string-like types.
    fn try_from(list: &[T]) -> Result<Self, Self::Error> {
        let _ = i32::try_from(list.len()).map_err(common::Error::wrapper)?;
        let mut elements: Vec<ustring::UChar> = Vec::with_capacity(list.len());
        for element in list {
            let uchar = ustring::UChar::try_from(element.as_ref())?;
            elements.push(uchar);
        }
        let pointers = elements.iter().map(|e| e.as_c_ptr()).collect();
        let strlens = elements
            .iter()
            .map(|e| i32::try_from(e.len()).map_err(common::Error::wrapper))
            .collect::<Result<Vec<i32>, common::Error>>()?;
        Ok(UCharArray {
            elements,
            pointers,
            strlens,
        })
    }
}

impl UCharArray {
    /// Returns borrowed raw pointers to the element pointers and their lengths,
    /// along with the total number of elements.
    ///
    /// The returned pointers remain valid only for as long as `self` is alive
    /// and unmodified.
    fn as_pascal_strings(&self) -> (*const *const sys::UChar, *const i32, usize) {
        (
            self.pointers.as_ptr(),
            self.strlens.as_ptr(),
            self.elements.len(),
        )
    }

    /// Returns the number of elements in the array.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.elements.len()
    }
}

#[cfg(test)]
mod testing {
    use crate::*;

    #[test]
    fn test_pascal_strings() {
        let array = UCharArray::try_from(&["eenie", "meenie", "minie", "moe"][..])
            .expect("created with success");
        let array_len = array.len();
        let (strings, strlens, len) = array.as_pascal_strings();
        assert_eq!(len, array_len);

        // Verify the borrowed pointers and lengths match the original strings
        // without taking ownership or leaking `array`.
        let ptrs = unsafe { std::slice::from_raw_parts(strings, len) };
        let lens = unsafe { std::slice::from_raw_parts(strlens, len) };
        let result = ptrs
            .iter()
            .zip(lens.iter())
            .map(|(&ptr, &elem_len)| {
                let slice =
                    unsafe { std::slice::from_raw_parts(ptr, usize::try_from(elem_len).unwrap()) };
                let u = ustring::UChar::from(slice.to_vec());
                String::try_from(&u).expect("conversion is a success")
            })
            .collect::<Vec<String>>();
        assert_eq!(vec!["eenie", "meenie", "minie", "moe"], result);
    }

    #[test]
    fn test_formatting() {
        let array = ["eenie", "meenie", "minie", "moe"];
        let formatter = crate::UListFormatter::try_new("en-US").expect("has list format");
        let result = formatter.format(&array).expect("formatting succeeds");
        assert_eq!("eenie, meenie, minie, and moe", result);
    }

    #[test]
    fn test_formatting_nl() {
        let array = ["Kwik", "Kwek", "Kwak"]; // Huey, Dewey, and Louie.
        let formatter = crate::UListFormatter::try_new("nl").expect("has list format");
        let result = formatter.format(&array).expect("formatting succeeds");
        assert_eq!("Kwik, Kwek en Kwak", result);
    }

    #[test]
    fn test_formatting_styled() {
        let array = ["Kwik", "Kwek", "Kwak"];
        let formatter = crate::UListFormatter::try_new_styled(
            "nl",
            sys::UListFormatterType::ULISTFMT_TYPE_OR,
            sys::UListFormatterWidth::ULISTFMT_WIDTH_WIDE,
        )
        .expect("has list format");
        let result = formatter.format(&array).expect("formatting succeeds");
        assert_eq!("Kwik, Kwek of Kwak", result);
    }

    #[test]
    fn test_formatting_longer_than_initial_buffer() {
        let long_a = "a".repeat(300);
        let long_b = "b".repeat(300);
        let formatter = crate::UListFormatter::try_new("en-US").expect("has list format");
        let result = formatter
            .format(&[long_a.as_str(), long_b.as_str()])
            .expect("formatting succeeds");
        assert_eq!(format!("{} and {}", long_a, long_b), result);
    }
}
