# 入力欄を 1 つ出し、中身が変わるたびにファイルへ書くアプリ（tests.rs が動かし、そこへ打つ）。
param([string]$Kind, [string]$Out)
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object Windows.Forms.Form -Property @{ Text = 'panther-field'; Width = 500; Height = 200; TopMost = $true }
$field = if ($Kind -eq 'two') { New-Object Windows.Forms.RichTextBox } else { New-Object Windows.Forms.TextBox }
if ($Kind -eq 'secret') { $field.UseSystemPasswordChar = $true }
$field.Dock = 'Fill'
$field.Font = New-Object Drawing.Font('Yu Gothic UI', 20)
$field.add_TextChanged({ [IO.File]::WriteAllText($Out, $field.Text) })
$form.Controls.Add($field)
# 届いたキーを、修飾キーと一緒に 1 行ずつ書く。`two` は、Tab で移れる 2 つ目の入力欄を足す。
$form.KeyPreview = $true
$form.add_KeyDown({ [IO.File]::AppendAllText("$Out.keys", "$($_.KeyData)`n") })
if ($Kind -eq 'two') {
  $next = New-Object Windows.Forms.TextBox -Property @{ Dock = 'Bottom' }
  $next.add_TextChanged({ [IO.File]::WriteAllText("$Out.next", $next.Text) })
  $form.Controls.Add($next)
}
$form.add_Shown({ $form.Activate(); $field.Focus() })
[Windows.Forms.Application]::Run($form)
