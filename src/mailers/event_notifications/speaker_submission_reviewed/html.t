<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>Your talk proposal result: {{ event.title | escape_html }}</title>
</head>
<body style="margin:0;padding:0;background-color:#ffffff;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background-color:#ffffff;">
<tr><td align="left" style="padding:24px 16px;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:560px;width:100%;">
<tr><td align="left" style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Hi {{ recipient_name | escape_html }},</p>
{% if approved %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Congratulations! Your talk &quot;<strong>{{ topic_title | escape_html }}</strong>&quot; has been <strong>approved</strong> for <strong>{{ event.title | escape_html }}</strong>. We're excited to have you as a speaker.</p>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Next steps</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{% if materials_closes_at_local %}Please upload your slides by <strong>{{ materials_closes_at_local | escape_html }}</strong>.{% else %}Please upload your slides on the proposal page.{% endif %}{% if attendee_application_cancelled %}<br>Your attendee registration was canceled because you're now a speaker. You don't need to register as an attendee.{% endif %}</div></div>
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 20px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ submission_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">Open your proposal</a></td></tr></table>
{% else %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Thank you for proposing &quot;<strong>{{ topic_title | escape_html }}</strong>&quot; for <strong>{{ event.title | escape_html }}</strong>. We're sorry, but we <strong>couldn't include your talk</strong> this time.</p>
{% if review_note %}<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Feedback from the organizers</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{{ review_note | escape_html }}</div></div>
{% endif %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">We would love to see you propose again for a future event.</p>
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 20px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ submission_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">View your proposal</a></td></tr></table>
{% endif %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Message us in the <a href="{{ contact_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">FCAJ Da Nang Facebook group</a>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;margin-bottom:0;">FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang</p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>
