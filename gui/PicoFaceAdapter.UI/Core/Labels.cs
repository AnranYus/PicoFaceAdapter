using PicoFaceAdapter.Ipc.Proto;

namespace PicoFaceAdapter.UI.Core;

public static class Labels
{
    public static readonly FaceRegion[] RegionOrder =
    [
        FaceRegion.RegionEyes,
        FaceRegion.RegionBrows,
        FaceRegion.RegionCheeks,
        FaceRegion.RegionNose,
        FaceRegion.RegionMouth,
        FaceRegion.RegionJaw,
        FaceRegion.RegionTongue,
    ];

    public static string Region(FaceRegion region) => region switch
    {
        FaceRegion.RegionEyes => "眼部",
        FaceRegion.RegionBrows => "眉毛",
        FaceRegion.RegionCheeks => "脸颊",
        FaceRegion.RegionNose => "鼻子",
        FaceRegion.RegionMouth => "嘴部",
        FaceRegion.RegionJaw => "下颌",
        FaceRegion.RegionTongue => "舌头",
        _ => region.ToString(),
    };

    public static string Error(string code) => code switch
    {
        "NATIVE_EYE_INACTIVE" => "原生眼动未就绪",
        "STEAMVR_ACTIVE" => "SteamVR 正在使用",
        "DRIVER_ERROR" => "驱动操作失败",
        "IO_ERROR" => "写入失败",
        "INVALID_JSON" => "无法识别的预设文件",
        "INVALID_RANGE" => "超出区间",
        "DELETE_FAILED" => "无法删除",
        "AUTOSTART_FAILED" => "开机启动未生效",
        "NOT_FOUND" => "找不到预设",
        "TIMEOUT" => "核心无响应",
        _ => "操作失败",
    };

    public static string Hz(float hz) => hz > 0.5f ? $"{hz:0} Hz" : "—";

    public static string Uptime(ulong seconds) =>
        $"{seconds / 3600}:{seconds / 60 % 60:00}:{seconds % 60:00}";

    public static string ShortId(string id) =>
        id.Length > 16 ? $"{id[..9]}…{id[^4..]}" : id;
}
