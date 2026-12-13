using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using PicoFaceAdapter.Ipc.Proto;
using PicoFaceAdapter.UI.Controls;
using PicoFaceAdapter.UI.Core;
using Windows.Storage.Pickers;
using Windows.System;

namespace PicoFaceAdapter.UI.Pages;

public sealed partial class ProfilesPage : Page
{
    const string DefaultProfileId = "default";

    readonly CoreSession _session = CoreSession.Current;
    readonly List<string> _bindingChoices = [];
    string? _renamingId;
    string _lastActiveId = string.Empty;
    string _lastAvatarId = string.Empty;
    bool _lastConnected;
    bool _syncingBinding;

    public ProfilesPage()
    {
        InitializeComponent();
        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
    }

    static Style S(string key) => (Style)Application.Current.Resources[key];

    void OnLoaded(object sender, RoutedEventArgs e)
    {
        _session.ProfilesChanged += Rebuild;
        _session.AvatarsChanged += Rebuild;
        _session.StatusChanged += OnStatusChanged;
        var status = _session.Status;
        _lastActiveId = status.ActiveProfileId;
        _lastAvatarId = status.CurrentAvatarId;
        _lastConnected = status.VrchatConnected;
        Rebuild();
    }

    void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _session.ProfilesChanged -= Rebuild;
        _session.AvatarsChanged -= Rebuild;
        _session.StatusChanged -= OnStatusChanged;
    }

    void Rebuild()
    {
        BuildCurrent();
        BuildProfiles();
    }

    void OnStatusChanged()
    {
        var status = _session.Status;
        if (status.ActiveProfileId == _lastActiveId && status.CurrentAvatarId == _lastAvatarId && status.VrchatConnected == _lastConnected)
        {
            BuildCurrentText();
            return;
        }
        _lastActiveId = status.ActiveProfileId;
        _lastAvatarId = status.CurrentAvatarId;
        _lastConnected = status.VrchatConnected;
        Rebuild();
    }

    string BoundProfileId(string avatarId) =>
        _session.Avatars.Bindings.FirstOrDefault(b => b.AvatarId == avatarId)?.ProfileId ?? string.Empty;

    string ProfileName(string profileId) =>
        _session.Profiles.FirstOrDefault(p => p.Id == profileId)?.Name ?? string.Empty;

    void BuildCurrentText()
    {
        var status = _session.Status;
        if (status.CurrentAvatarId.Length == 0)
        {
            return;
        }
        CurrentName.Text = _session.AvatarName(status.CurrentAvatarId);
        CurrentParams.Text = $"{status.MatchedFloatParams + status.MatchedBinaryParams} 参数";
    }

    void BuildCurrent()
    {
        var status = _session.Status;
        var visible = status.VrchatConnected && status.CurrentAvatarId.Length > 0;
        CurrentCard.Visibility = visible ? Visibility.Visible : Visibility.Collapsed;
        if (!visible)
        {
            return;
        }
        BuildCurrentText();
        AutomationProperties.SetName(CurrentBinding, $"{CurrentName.Text} 预设");

        _syncingBinding = true;
        _bindingChoices.Clear();
        _bindingChoices.Add(string.Empty);
        _bindingChoices.AddRange(_session.Profiles.Select(p => p.Id));
        CurrentBinding.ItemsSource = new[] { "—" }.Concat(_session.Profiles.Select(p => p.Name)).ToList();
        CurrentBinding.SelectedIndex = Math.Max(0, _bindingChoices.IndexOf(BoundProfileId(status.CurrentAvatarId)));
        _syncingBinding = false;
    }

    async void OnCurrentBindingChanged(object sender, SelectionChangedEventArgs e)
    {
        var index = CurrentBinding.SelectedIndex;
        var avatarId = _session.Status.CurrentAvatarId;
        if (_syncingBinding || index < 0 || index >= _bindingChoices.Count || avatarId.Length == 0)
        {
            return;
        }
        var profileId = _bindingChoices[index];
        if (profileId != BoundProfileId(avatarId))
        {
            await Bind(avatarId, profileId);
        }
    }

    string UniqueName(string baseName)
    {
        var names = _session.Profiles.Select(p => p.Name).ToHashSet(StringComparer.OrdinalIgnoreCase);
        if (!names.Contains(baseName))
        {
            return baseName;
        }
        for (var i = 2; ; i++)
        {
            var candidate = $"{baseName} {i}";
            if (!names.Contains(candidate))
            {
                return candidate;
            }
        }
    }

    bool FocusInside(Panel panel)
    {
        if (FocusManager.GetFocusedElement(XamlRoot) is not TextBox box)
        {
            return false;
        }
        DependencyObject? node = box;
        while (node != null)
        {
            if (node == panel)
            {
                return true;
            }
            node = VisualTreeHelper.GetParent(node);
        }
        return false;
    }

    void BuildProfiles() => BuildProfiles(false);

    void BuildProfiles(bool force)
    {
        if (!force && _renamingId != null && XamlRoot != null && FocusInside(ProfileList))
        {
            return;
        }
        ProfileList.Children.Clear();
        var activeId = _session.Status.ActiveProfileId;
        foreach (var profile in _session.Profiles)
        {
            if (ProfileList.Children.Count > 0)
            {
                ProfileList.Children.Add(new Rectangle { Style = S("ListDividerStyle") });
            }
            ProfileList.Children.Add(ProfileRow(profile, profile.Id == activeId));
        }
    }

    UIElement ProfileRow(ProfileSummary profile, bool active)
    {
        var grid = new Grid
        {
            ColumnSpacing = 8,
            Padding = new Thickness(18, 12, 10, 14),
        };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var body = new StackPanel { Spacing = 6 };
        var radio = new RadioButton
        {
            GroupName = "profiles",
            IsChecked = active,
            MinWidth = 0,
        };
        AutomationProperties.SetName(radio, profile.Name);
        radio.Checked += async (_, _) =>
        {
            if (profile.Id == _session.Status.ActiveProfileId)
            {
                return;
            }
            await _session.TryCallAsync(new Request { SetActiveProfile = new SetActiveProfileReq { Id = profile.Id } });
            await _session.RefreshStatusAsync();
        };

        if (_renamingId == profile.Id)
        {
            var editor = new StackPanel { Orientation = Orientation.Horizontal };
            editor.Children.Add(radio);
            editor.Children.Add(RenameBox(profile));
            body.Children.Add(editor);
        }
        else
        {
            radio.Content = new TextBlock
            {
                Text = profile.Name,
                TextTrimming = TextTrimming.CharacterEllipsis,
                FontWeight = active ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal,
            };
            body.Children.Add(radio);
        }

        var chips = new WrapPanel { Margin = new Thickness(28, 0, 0, 0) };
        foreach (var avatarId in profile.BoundAvatarIds)
        {
            chips.Children.Add(AvatarChip(avatarId));
        }
        var add = new Button { Style = S("AddChipButtonStyle") };
        var label = $"{profile.Name} 添加模型";
        AutomationProperties.SetName(add, label);
        ToolTipService.SetToolTip(add, "添加模型");
        add.Flyout = PickerFlyout(profile.Id);
        chips.Children.Add(add);
        body.Children.Add(chips);
        grid.Children.Add(body);

        var more = new Button
        {
            Style = S("IconButtonStyle"),
            VerticalAlignment = VerticalAlignment.Top,
            Content = new FontIcon { Glyph = "", FontSize = 14 },
        };
        AutomationProperties.SetName(more, $"{profile.Name} 更多");
        more.Flyout = MoreMenu(profile, more);
        Grid.SetColumn(more, 1);
        grid.Children.Add(more);
        return grid;
    }

    TextBox RenameBox(ProfileSummary profile)
    {
        var box = new TextBox
        {
            Text = profile.Name,
            MinWidth = 200,
            MaxLength = 64,
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetName(box, "名称");
        var done = false;
        async void Commit(bool keep)
        {
            if (done)
            {
                return;
            }
            done = true;
            _renamingId = null;
            var name = box.Text.Trim();
            if (keep && name.Length > 0 && name != profile.Name)
            {
                await Rename(profile.Id, name);
            }
            BuildProfiles(true);
        }
        box.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Enter)
            {
                e.Handled = true;
                Commit(true);
            }
            else if (e.Key == VirtualKey.Escape)
            {
                e.Handled = true;
                Commit(false);
            }
        };
        box.LostFocus += (_, _) => Commit(true);
        box.Loaded += (_, _) =>
        {
            box.Focus(FocusState.Programmatic);
            box.SelectAll();
        };
        return box;
    }

    Border AvatarChip(string avatarId)
    {
        var name = _session.AvatarName(avatarId);
        var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        if (avatarId == _session.Status.CurrentAvatarId)
        {
            var dot = new Ellipse { Style = S("DotSuccessStyle") };
            AutomationProperties.SetName(dot, "当前模型");
            content.Children.Add(dot);
        }
        var text = new TextBlock
        {
            Text = name,
            FontSize = 12,
            MaxWidth = 200,
            TextTrimming = TextTrimming.CharacterEllipsis,
            VerticalAlignment = VerticalAlignment.Center,
        };
        ToolTipService.SetToolTip(text, name);
        content.Children.Add(text);
        var remove = new Button
        {
            Style = S("ChipCloseButtonStyle"),
            Content = new FontIcon { Glyph = "", FontSize = 8 },
        };
        AutomationProperties.SetName(remove, $"移除 {name}");
        remove.Click += async (_, _) => await Bind(avatarId, string.Empty);
        content.Children.Add(remove);
        return new Border { Style = S("AvatarChipStyle"), Child = content };
    }

    List<string> Candidates()
    {
        var avatars = _session.Avatars;
        var current = _session.Status.CurrentAvatarId;
        var ids = new List<string>();
        if (current.Length > 0)
        {
            ids.Add(current);
        }
        ids.AddRange(avatars.KnownAvatars.Select(a => a.Id));
        ids.AddRange(avatars.RecentAvatarIds);
        ids.AddRange(avatars.Bindings.Select(b => b.AvatarId));
        return ids
            .Where(i => i.Length > 0)
            .Distinct()
            .Select((id, order) => (id, order))
            .OrderBy(x => x.id == current ? 0 : Drivable(x.id) ? 1 : 2)
            .ThenBy(x => x.order)
            .Select(x => x.id)
            .ToList();
    }

    bool Drivable(string avatarId)
    {
        var known = _session.Avatars.KnownAvatars.FirstOrDefault(a => a.Id == avatarId);
        return known == null || known.FaceParamCount > 0;
    }

    Flyout PickerFlyout(string profileId)
    {
        var flyout = new Flyout { Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft };
        var list = new StackPanel();
        var search = new AutoSuggestBox { QueryIcon = new SymbolIcon(Symbol.Find) };
        AutomationProperties.SetName(search, "搜索模型");
        var panel = new StackPanel { Width = 320, Spacing = 6 };
        panel.Children.Add(search);
        panel.Children.Add(new ScrollViewer { MaxHeight = 360, Content = list });
        flyout.Content = panel;

        void Fill()
        {
            list.Children.Clear();
            var query = search.Text.Trim();
            foreach (var avatarId in Candidates())
            {
                var name = _session.AvatarName(avatarId);
                if (query.Length > 0
                    && !name.Contains(query, StringComparison.OrdinalIgnoreCase)
                    && !avatarId.Contains(query, StringComparison.OrdinalIgnoreCase))
                {
                    continue;
                }
                list.Children.Add(PickerRow(avatarId, name, profileId, flyout));
            }
        }

        search.TextChanged += (_, args) =>
        {
            if (args.Reason == AutoSuggestionBoxTextChangeReason.UserInput)
            {
                Fill();
            }
        };
        flyout.Opening += (_, _) =>
        {
            search.Text = string.Empty;
            Fill();
        };
        return flyout;
    }

    Button PickerRow(string avatarId, string name, string profileId, Flyout flyout)
    {
        var bound = BoundProfileId(avatarId);
        var here = bound == profileId;
        var grid = new Grid { ColumnSpacing = 10 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(16) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        if (here)
        {
            grid.Children.Add(new FontIcon { Style = S("CheckGlyphStyle") });
        }
        var title = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        title.Children.Add(new TextBlock { Text = name, TextTrimming = TextTrimming.CharacterEllipsis, MaxWidth = 200 });
        if (avatarId == _session.Status.CurrentAvatarId)
        {
            var dot = new Ellipse { Style = S("DotSuccessStyle") };
            AutomationProperties.SetName(dot, "当前模型");
            title.Children.Add(dot);
        }
        Grid.SetColumn(title, 1);
        grid.Children.Add(title);
        if (bound.Length > 0 && !here)
        {
            var other = new TextBlock { Text = ProfileName(bound), Style = S("CaptionTextStyle"), MaxWidth = 100, TextTrimming = TextTrimming.CharacterEllipsis };
            Grid.SetColumn(other, 2);
            grid.Children.Add(other);
        }
        var row = new Button
        {
            Style = S("RowButtonStyle"),
            Content = grid,
            Opacity = Drivable(avatarId) ? 1 : 0.45,
        };
        AutomationProperties.SetName(row, name);
        row.Click += async (_, _) =>
        {
            flyout.Hide();
            await Bind(avatarId, here ? string.Empty : profileId);
        };
        return row;
    }

    MenuFlyout MoreMenu(ProfileSummary profile, Button anchor)
    {
        var menu = new MenuFlyout { Placement = FlyoutPlacementMode.BottomEdgeAlignedRight };
        MenuFlyoutItem Item(string text, string glyph, Action click)
        {
            var item = new MenuFlyoutItem { Text = text, Icon = new FontIcon { Glyph = glyph } };
            item.Click += (_, _) => click();
            menu.Items.Add(item);
            return item;
        }
        Item("重命名", "", () =>
        {
            _renamingId = profile.Id;
            BuildProfiles(true);
        });
        Item("复制", "", async () => await Duplicate(profile));
        Item("导出", "", async () => await Export(profile));
        menu.Items.Add(new MenuFlyoutSeparator());
        var delete = Item("删除", "", () => DeleteFlyout(profile).ShowAt(anchor));
        delete.IsEnabled = profile.Id != DefaultProfileId;
        return menu;
    }

    Flyout DeleteFlyout(ProfileSummary profile)
    {
        var flyout = new Flyout { Placement = FlyoutPlacementMode.BottomEdgeAlignedRight };
        var panel = new StackPanel { Spacing = 12, MaxWidth = 260 };
        panel.Children.Add(new TextBlock { Text = $"删除「{profile.Name}」？", TextWrapping = TextWrapping.WrapWholeWords });
        var confirm = new Button { Content = "删除", Style = S("DangerButtonStyle"), HorizontalAlignment = HorizontalAlignment.Right };
        confirm.Click += async (_, _) =>
        {
            flyout.Hide();
            await _session.TryCallAsync(new Request { DeleteProfile = new DeleteProfileReq { Id = profile.Id } });
            await _session.RefreshProfilesAsync();
            await _session.RefreshAvatarsAsync();
            await _session.RefreshStatusAsync();
        };
        panel.Children.Add(confirm);
        flyout.Content = panel;
        return flyout;
    }

    async Task<ProfileData?> Load(string id)
    {
        var resp = await _session.TryCallAsync(new Request { GetProfile = new GetProfileReq { Id = id } });
        return resp?.ProfileData;
    }

    async Task<ProfileData?> Save(ProfileData profile)
    {
        var resp = await _session.TryCallAsync(new Request { SaveProfile = new SaveProfileReq { Profile = profile } });
        if (resp?.ProfileData != null)
        {
            _session.ApplyProfileData(resp.ProfileData);
            await _session.RefreshProfilesAsync();
        }
        return resp?.ProfileData;
    }

    async Task Rename(string id, string name)
    {
        var profile = await Load(id);
        if (profile == null)
        {
            BuildProfiles(true);
            return;
        }
        profile.Name = name;
        if (await Save(profile) == null)
        {
            BuildProfiles(true);
        }
    }

    async Task Duplicate(ProfileSummary source)
    {
        var profile = await Load(source.Id);
        if (profile == null)
        {
            return;
        }
        profile.Id = string.Empty;
        profile.Name = UniqueName($"{source.Name} 副本");
        var saved = await Save(profile);
        if (saved != null)
        {
            _renamingId = saved.Id;
            BuildProfiles(true);
        }
    }

    async void OnNew(object sender, RoutedEventArgs e)
    {
        var saved = await Save(new ProfileData { Name = UniqueName("新预设"), SymmetryLinkEnabled = true });
        if (saved != null)
        {
            _renamingId = saved.Id;
            BuildProfiles(true);
        }
    }

    static IntPtr WindowHandle => WinRT.Interop.WindowNative.GetWindowHandle(App.Window);

    static string SafeFileName(string name)
    {
        var invalid = System.IO.Path.GetInvalidFileNameChars();
        var safe = new string(name.Select(c => invalid.Contains(c) ? '_' : c).ToArray()).Trim();
        return safe.Length == 0 ? "profile" : safe;
    }

    async Task Export(ProfileSummary profile)
    {
        var resp = await _session.TryCallAsync(new Request { ExportProfileJson = new ExportProfileJsonReq { Id = profile.Id } });
        if (resp?.ExportProfileJson == null)
        {
            return;
        }
        var picker = new FileSavePicker { SuggestedFileName = SafeFileName(profile.Name) };
        picker.FileTypeChoices.Add("JSON", [".json"]);
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WindowHandle);
        var file = await picker.PickSaveFileAsync();
        if (file == null)
        {
            return;
        }
        try
        {
            await File.WriteAllTextAsync(file.Path, resp.ExportProfileJson.JsonContent);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            _session.Raise(new Notice(InfoBarSeverity.Error, Labels.Error("IO_ERROR"), file.Path));
        }
    }

    async void OnImport(object sender, RoutedEventArgs e)
    {
        var picker = new FileOpenPicker();
        picker.FileTypeFilter.Add(".json");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WindowHandle);
        var file = await picker.PickSingleFileAsync();
        if (file == null)
        {
            return;
        }
        string json;
        try
        {
            json = await File.ReadAllTextAsync(file.Path);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException)
        {
            _session.Raise(new Notice(InfoBarSeverity.Error, Labels.Error("INVALID_JSON"), file.Path));
            return;
        }
        var resp = await _session.TryCallAsync(new Request { ImportProfileJson = new ImportProfileJsonReq { JsonContent = json } });
        if (resp?.ProfileData != null)
        {
            await _session.RefreshProfilesAsync();
        }
    }

    async Task Bind(string avatarId, string profileId)
    {
        var label = _session.Avatars.Bindings.FirstOrDefault(b => b.AvatarId == avatarId)?.DisplayLabel ?? string.Empty;
        await _session.TryCallAsync(new Request
        {
            SetAvatarBinding = new SetAvatarBindingReq { AvatarId = avatarId, ProfileId = profileId, DisplayLabel = label },
        });
        await _session.RefreshAvatarsAsync();
        await _session.RefreshProfilesAsync();
    }
}
