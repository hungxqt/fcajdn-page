<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>{% if after_approval %}Your speaker slot has been withdrawn{% else %}Your talk proposal has been revoked{% endif %}: {{ event.title | escape_html }}</title>
</head>
<body style="margin:0;padding:0;background-color:#ffffff;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background-color:#ffffff;">
<tr><td align="left" style="padding:24px 16px;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:560px;width:100%;">
<tr><td align="left" style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Hi {{ recipient_name | escape_html }},</p>
{% if after_approval %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">We're sorry to let you know that the organizers have <strong>withdrawn your talk</strong> &quot;<strong>{{ topic_title | escape_html }}</strong>&quot; at <strong>{{ event.title | escape_html }}</strong>.</p>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">What this means</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Your speaker status and the QR ticket that came with it are no longer valid, and self-service registration or proposal submission for this event is disabled.</div></div>
{% else %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">We're sorry to let you know that the organizers have <strong>revoked your talk proposal</strong> &quot;<strong>{{ topic_title | escape_html }}</strong>&quot; for <strong>{{ event.title | escape_html }}</strong>.</p>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">What this means</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Your proposal is closed, and self-service registration or proposal submission for this event is disabled.</div></div>
{% endif %}{% if revoke_note %}<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Note from the organizers</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{{ revoke_note | escape_html }}</div></div>
{% endif %}<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Next steps</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">You can also see your proposal here:</div></div>
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 20px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ submission_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">View your proposal</a></td></tr></table>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">We're sorry for the change and thank you for the time you put into your proposal.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Message us in the <a href="{{ contact_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">FCAJ Da Nang Facebook group</a>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;margin-bottom:0;">FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang</p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>
