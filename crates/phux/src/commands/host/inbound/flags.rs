//! Join flags are decided before a single-use ticket is redeemed.

use phux_config::UplinkLink;

/// The link `phux host join` will record, or why the flags cannot redeem
/// this code. A `--share-only` join of a full code is refused here, so the
/// hub never enrolls a satellite credential.
pub(super) fn requested_link(
    code_link: UplinkLink,
    mail_only: bool,
    share_only: bool,
) -> Result<UplinkLink, &'static str> {
    let requested = match (mail_only, share_only) {
        (true, true) => return Err("--mail-only and --share-only are different joins"),
        (true, false) => UplinkLink::MailOnly,
        (false, true) => UplinkLink::ShareOnly,
        (false, false) => code_link,
    };
    if share_only && code_link == UplinkLink::Full {
        return Err("a full join code cannot be redeemed with --share-only");
    }
    if code_link != UplinkLink::Full && code_link != requested {
        return Err("this code is a different kind of join");
    }
    Ok(requested)
}

/// Validate, then redeem. The redeem closure is not called when the flags
/// are refused.
#[cfg(test)]
fn check_then_redeem<T>(
    code_link: UplinkLink,
    mail_only: bool,
    share_only: bool,
    redeem: impl FnOnce(UplinkLink) -> T,
) -> Result<T, &'static str> {
    let requested = requested_link(code_link, mail_only, share_only)?;
    Ok(redeem(requested))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_only_does_not_redeem_a_full_code() {
        let mut redeemed = false;
        let result = check_then_redeem(UplinkLink::Full, false, true, |_| {
            redeemed = true;
        });
        assert!(result.is_err());
        assert!(!redeemed, "the single-use ticket stays unspent");
        assert_eq!(
            requested_link(UplinkLink::ShareOnly, false, true).unwrap(),
            UplinkLink::ShareOnly
        );
    }
}
