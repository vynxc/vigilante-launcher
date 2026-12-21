.text
.globl HidD_FlushQueue
.p2align 4
HidD_FlushQueue:
    jmp qword ptr [rip + HID_ORIGINALS + 0]
.globl HidD_FreePreparsedData
.p2align 4
HidD_FreePreparsedData:
    jmp qword ptr [rip + HID_ORIGINALS + 8]
.globl HidD_GetAttributes
.p2align 4
HidD_GetAttributes:
    jmp qword ptr [rip + HID_ORIGINALS + 16]
.globl HidD_GetConfiguration
.p2align 4
HidD_GetConfiguration:
    jmp qword ptr [rip + HID_ORIGINALS + 24]
.globl HidD_GetFeature
.p2align 4
HidD_GetFeature:
    jmp qword ptr [rip + HID_ORIGINALS + 32]
.globl HidD_GetHidGuid
.p2align 4
HidD_GetHidGuid:
    jmp qword ptr [rip + HID_ORIGINALS + 40]
.globl HidD_GetIndexedString
.p2align 4
HidD_GetIndexedString:
    jmp qword ptr [rip + HID_ORIGINALS + 48]
.globl HidD_GetInputReport
.p2align 4
HidD_GetInputReport:
    jmp qword ptr [rip + HID_ORIGINALS + 56]
.globl HidD_GetManufacturerString
.p2align 4
HidD_GetManufacturerString:
    jmp qword ptr [rip + HID_ORIGINALS + 64]
.globl HidD_GetMsGenreDescriptor
.p2align 4
HidD_GetMsGenreDescriptor:
    jmp qword ptr [rip + HID_ORIGINALS + 72]
.globl HidD_GetNumInputBuffers
.p2align 4
HidD_GetNumInputBuffers:
    jmp qword ptr [rip + HID_ORIGINALS + 80]
.globl HidD_GetPhysicalDescriptor
.p2align 4
HidD_GetPhysicalDescriptor:
    jmp qword ptr [rip + HID_ORIGINALS + 88]
.globl HidD_GetPreparsedData
.p2align 4
HidD_GetPreparsedData:
    jmp qword ptr [rip + HID_ORIGINALS + 96]
.globl HidD_GetProductString
.p2align 4
HidD_GetProductString:
    jmp qword ptr [rip + HID_ORIGINALS + 104]
.globl HidD_GetSerialNumberString
.p2align 4
HidD_GetSerialNumberString:
    jmp qword ptr [rip + HID_ORIGINALS + 112]
.globl HidD_Hello
.p2align 4
HidD_Hello:
    jmp qword ptr [rip + HID_ORIGINALS + 120]
.globl HidD_SetConfiguration
.p2align 4
HidD_SetConfiguration:
    jmp qword ptr [rip + HID_ORIGINALS + 128]
.globl HidD_SetFeature
.p2align 4
HidD_SetFeature:
    jmp qword ptr [rip + HID_ORIGINALS + 136]
.globl HidD_SetNumInputBuffers
.p2align 4
HidD_SetNumInputBuffers:
    jmp qword ptr [rip + HID_ORIGINALS + 144]
.globl HidD_SetOutputReport
.p2align 4
HidD_SetOutputReport:
    jmp qword ptr [rip + HID_ORIGINALS + 152]
.globl HidP_GetButtonArray
.p2align 4
HidP_GetButtonArray:
    jmp qword ptr [rip + HID_ORIGINALS + 160]
.globl HidP_GetButtonCaps
.p2align 4
HidP_GetButtonCaps:
    jmp qword ptr [rip + HID_ORIGINALS + 168]
.globl HidP_GetCaps
.p2align 4
HidP_GetCaps:
    jmp qword ptr [rip + HID_ORIGINALS + 176]
.globl HidP_GetData
.p2align 4
HidP_GetData:
    jmp qword ptr [rip + HID_ORIGINALS + 184]
.globl HidP_GetExtendedAttributes
.p2align 4
HidP_GetExtendedAttributes:
    jmp qword ptr [rip + HID_ORIGINALS + 192]
.globl HidP_GetLinkCollectionNodes
.p2align 4
HidP_GetLinkCollectionNodes:
    jmp qword ptr [rip + HID_ORIGINALS + 200]
.globl HidP_GetScaledUsageValue
.p2align 4
HidP_GetScaledUsageValue:
    jmp qword ptr [rip + HID_ORIGINALS + 208]
.globl HidP_GetSpecificButtonCaps
.p2align 4
HidP_GetSpecificButtonCaps:
    jmp qword ptr [rip + HID_ORIGINALS + 216]
.globl HidP_GetSpecificValueCaps
.p2align 4
HidP_GetSpecificValueCaps:
    jmp qword ptr [rip + HID_ORIGINALS + 224]
.globl HidP_GetUsageValue
.p2align 4
HidP_GetUsageValue:
    jmp qword ptr [rip + HID_ORIGINALS + 232]
.globl HidP_GetUsageValueArray
.p2align 4
HidP_GetUsageValueArray:
    jmp qword ptr [rip + HID_ORIGINALS + 240]
.globl HidP_GetUsages
.p2align 4
HidP_GetUsages:
    jmp qword ptr [rip + HID_ORIGINALS + 248]
.globl HidP_GetUsagesEx
.p2align 4
HidP_GetUsagesEx:
    jmp qword ptr [rip + HID_ORIGINALS + 256]
.globl HidP_GetValueCaps
.p2align 4
HidP_GetValueCaps:
    jmp qword ptr [rip + HID_ORIGINALS + 264]
.globl HidP_GetVersionInternal
.p2align 4
HidP_GetVersionInternal:
    jmp qword ptr [rip + HID_ORIGINALS + 272]
.globl HidP_InitializeReportForID
.p2align 4
HidP_InitializeReportForID:
    jmp qword ptr [rip + HID_ORIGINALS + 280]
.globl HidP_MaxDataListLength
.p2align 4
HidP_MaxDataListLength:
    jmp qword ptr [rip + HID_ORIGINALS + 288]
.globl HidP_MaxUsageListLength
.p2align 4
HidP_MaxUsageListLength:
    jmp qword ptr [rip + HID_ORIGINALS + 296]
.globl HidP_SetButtonArray
.p2align 4
HidP_SetButtonArray:
    jmp qword ptr [rip + HID_ORIGINALS + 304]
.globl HidP_SetData
.p2align 4
HidP_SetData:
    jmp qword ptr [rip + HID_ORIGINALS + 312]
.globl HidP_SetScaledUsageValue
.p2align 4
HidP_SetScaledUsageValue:
    jmp qword ptr [rip + HID_ORIGINALS + 320]
.globl HidP_SetUsageValue
.p2align 4
HidP_SetUsageValue:
    jmp qword ptr [rip + HID_ORIGINALS + 328]
.globl HidP_SetUsageValueArray
.p2align 4
HidP_SetUsageValueArray:
    jmp qword ptr [rip + HID_ORIGINALS + 336]
.globl HidP_SetUsages
.p2align 4
HidP_SetUsages:
    jmp qword ptr [rip + HID_ORIGINALS + 344]
.globl HidP_TranslateUsagesToI8042ScanCodes
.p2align 4
HidP_TranslateUsagesToI8042ScanCodes:
    jmp qword ptr [rip + HID_ORIGINALS + 352]
.globl HidP_UnsetUsages
.p2align 4
HidP_UnsetUsages:
    jmp qword ptr [rip + HID_ORIGINALS + 360]
.globl HidP_UsageListDifference
.p2align 4
HidP_UsageListDifference:
    jmp qword ptr [rip + HID_ORIGINALS + 368]
